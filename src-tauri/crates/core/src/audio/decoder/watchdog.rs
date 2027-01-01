// SPDX-License-Identifier: MPL-2.0
//! Drops a connection that stops receiving after a network change or a wake from sleep, instead
//! of waiting for the read timeout. And, whatever the network does, one that leaves the decoder
//! waiting for data too long: that end-to-end guarantee does not depend on how the HTTP and
//! buffering libraries handle their own errors (one of them once spun forever on a dead body).

use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::super::network::NetState;
use super::Interrupt;

/// After a network change or a wake from sleep, a connection that receives nothing for this long
/// is dead (a live stream delivers several times per second). One that keeps receiving is kept:
/// switching Ethernet → Wi-Fi with both up does not cut the sound.
const STALL_AFTER_CHANGE: Duration = Duration::from_secs(3);

/// Why the watchdog dropped the connection, read once the decoder sees the stream end.
pub(super) type Fired = Arc<Mutex<Option<Interrupt>>>;

/// What the watchdog needs: the network state, and where to say why it fired.
pub(super) struct NetGuard {
    pub(super) net: watch::Receiver<NetState>,
    pub(super) fired: Fired,
}

/// When the connection last received data.
pub(super) struct Activity {
    base: Instant,
    last_ms: AtomicU64,
}

impl Activity {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            last_ms: AtomicU64::new(0),
        }
    }

    pub(super) fn touch(&self) {
        self.last_ms
            .store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    fn idle(&self) -> Duration {
        self.base
            .elapsed()
            .saturating_sub(Duration::from_millis(self.last_ms.load(Ordering::Relaxed)))
    }

    /// Returns once nothing was received for `limit`.
    pub(super) async fn silent_for(&self, limit: Duration) {
        loop {
            let idle = self.idle();
            if idle >= limit {
                return;
            }
            tokio::time::sleep(limit - idle).await;
        }
    }
}

/// Whether the decoder is waiting for data from the stream, and since when. Measured on the
/// reader's side: a full buffer (the sound output is not taking samples) is not a stall.
pub(super) struct Reading {
    base: Instant,
    /// Milliseconds since `base` when the pending read started; `NOT_READING` otherwise.
    since_ms: AtomicU64,
}

const NOT_READING: u64 = u64::MAX;

impl Reading {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            since_ms: AtomicU64::new(NOT_READING),
        }
    }

    fn waited(&self) -> Option<Duration> {
        match self.since_ms.load(Ordering::Relaxed) {
            NOT_READING => None,
            since => Some(
                self.base
                    .elapsed()
                    .saturating_sub(Duration::from_millis(since)),
            ),
        }
    }

    /// Returns once a single read has waited `limit` for its data.
    async fn starved_for(&self, limit: Duration) {
        loop {
            match self.waited() {
                Some(waited) if waited >= limit => return,
                Some(waited) => tokio::time::sleep(limit - waited).await,
                // A read starting now is noticed at most a quarter of `limit` late.
                None => tokio::time::sleep(limit / 4).await,
            }
        }
    }
}

/// The stream as the decoder reads it, telling [`Reading`] when a read is waiting.
pub(super) struct Watched<R> {
    inner: R,
    reading: Arc<Reading>,
}

impl<R> Watched<R> {
    pub(super) fn new(inner: R, reading: Arc<Reading>) -> Self {
        Self { inner, reading }
    }
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let since = self.reading.base.elapsed().as_millis() as u64;
        self.reading.since_ms.store(since, Ordering::Relaxed);
        let read = self.inner.read(buf);
        self.reading.since_ms.store(NOT_READING, Ordering::Relaxed);
        read
    }
}

/// Task that drops the connection when it stops receiving after a network change or a sleep, or
/// when the decoder waits too long for data. Ends with the stream (`Drop`).
pub(super) struct Watchdog(tokio::task::JoinHandle<()>);

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Watchdog {
    /// `net`: the network watch and its state when the stream opened (none: no network check).
    /// `fired`: where to say why the connection was dropped. `starved`: how long the decoder
    /// may wait for data.
    pub(super) fn spawn(
        runtime: &tokio::runtime::Handle,
        net: Option<(watch::Receiver<NetState>, NetState)>,
        fired: Option<Fired>,
        activity: Arc<Activity>,
        reading: Arc<Reading>,
        starved: Duration,
        stop: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self(runtime.spawn(async move {
            let why = tokio::select! {
                Some(why) = after_change(net, &activity) => why,
                () = reading.starved_for(starved) => {
                    tracing::warn!(
                        "no data from the stream for {} s: reconnecting",
                        starved.as_secs_f32()
                    );
                    Interrupt::Stalled
                }
            };
            if let Some(fired) = fired {
                *fired.lock().unwrap_or_else(|p| p.into_inner()) = Some(why);
            }
            stop();
        }))
    }
}

/// Returns why the connection must go once it stopped receiving after a network change or a
/// sleep; `None` when the network is not (or no longer) watched.
async fn after_change(
    net: Option<(watch::Receiver<NetState>, NetState)>,
    activity: &Activity,
) -> Option<Interrupt> {
    let (mut net, opened_at) = net?;
    // Nothing to check before a change; returns at once if one came since the opening.
    let changed = |now: &NetState| now.wake != opened_at.wake || now.network != opened_at.network;
    net.wait_for(changed).await.ok()?;
    // Then the stream has until STALL_AFTER_CHANGE without data: wait exactly that long after the
    // last data received, again and again while data keeps coming.
    activity.silent_for(STALL_AFTER_CHANGE).await;
    let now = *net.borrow();
    let why = if now.wake != opened_at.wake {
        Interrupt::Wake
    } else {
        Interrupt::Network
    };
    tracing::info!("{why}, and the stream stopped receiving: reconnecting");
    Some(why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::atomic::AtomicBool;

    /// A reader that blocks until `release` is set, like a stream waiting for data.
    struct Blocked(Arc<AtomicBool>);

    impl Read for Blocked {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            while !self.0.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(0)
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    }

    fn stopped_within(stopped: &AtomicBool, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if stopped.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        stopped.load(Ordering::SeqCst)
    }

    /// The decoder waits for data longer than allowed, with no network change: the connection
    /// is dropped and the watchdog says why.
    #[test]
    fn a_decoder_starved_of_data_drops_the_connection() {
        let runtime = runtime();
        let reading = Arc::new(Reading::new());
        let fired = Fired::default();
        let stopped = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let _watchdog = Watchdog::spawn(
            runtime.handle(),
            None,
            Some(fired.clone()),
            Arc::new(Activity::new()),
            reading.clone(),
            Duration::from_millis(200),
            move || flag.store(true, Ordering::SeqCst),
        );
        let mut source = Watched::new(Blocked(release.clone()), reading);
        let reader = std::thread::spawn(move || source.read(&mut [0u8; 16]));

        assert!(stopped_within(&stopped, Duration::from_secs(2)));
        assert_eq!(*fired.lock().unwrap(), Some(Interrupt::Stalled));
        release.store(true, Ordering::SeqCst);
        reader.join().unwrap().unwrap();
    }

    /// Nobody reading (the sound output is full, the decoder waits on it, not on the network):
    /// not a stall, however long it lasts.
    #[test]
    fn a_decoder_that_does_not_read_is_not_starved() {
        let runtime = runtime();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let _watchdog = Watchdog::spawn(
            runtime.handle(),
            None,
            None,
            Arc::new(Activity::new()),
            Arc::new(Reading::new()),
            Duration::from_millis(100),
            move || flag.store(true, Ordering::SeqCst),
        );
        assert!(!stopped_within(&stopped, Duration::from_millis(600)));
    }

    /// Reads that each get their data in time never add up to a stall.
    #[test]
    fn reads_answered_in_time_are_not_a_stall() {
        let runtime = runtime();
        let reading = Arc::new(Reading::new());
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let _watchdog = Watchdog::spawn(
            runtime.handle(),
            None,
            None,
            Arc::new(Activity::new()),
            reading.clone(),
            Duration::from_millis(300),
            move || flag.store(true, Ordering::SeqCst),
        );
        let mut source = Watched::new(&[0u8; 64][..], reading);
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(100));
            source.read_exact(&mut [0u8; 8]).unwrap();
        }
        assert!(!stopped.load(Ordering::SeqCst));
    }
}
