// SPDX-License-Identifier: MPL-2.0
//! One app at a time on its data: a second launch opens the window of the first, gives it the link
//! it was launched with, and ends.

use std::fs::{File, TryLockError};
use std::io;
#[cfg(unix)]
use std::io::{Read, Write};
use std::path::Path;

/// Held for the life of the app.
pub struct Instance {
    _lock: File,
    #[cfg(unix)]
    calls: std::os::unix::net::UnixListener,
}

/// Takes the data folder, or calls the app that has it, with this link, and returns `None`.
pub fn claim(data: &Path, link: Option<&str>) -> io::Result<Option<Instance>> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            call(data, link.unwrap_or_default());
            return Ok(None);
        }
        Err(TryLockError::Error(e)) => return Err(e),
    }
    Ok(Some(Instance {
        _lock: lock,
        #[cfg(unix)]
        calls: listener(data)?,
    }))
}

#[cfg(unix)]
const SOCKET: &str = "instance.sock";

#[cfg(unix)]
fn listener(data: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    let path = data.join(SOCKET);
    // Left by an app that was killed: the lock says nobody listens to it.
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::os::unix::net::UnixListener::bind(path)
}

#[cfg(unix)]
fn call(data: &Path, link: &str) {
    // The first app may be between its lock and its socket.
    for _ in 0..20 {
        if let Ok(mut app) = std::os::unix::net::UnixStream::connect(data.join(SOCKET)) {
            if let Err(e) = app.write_all(link.as_bytes()) {
                tracing::warn!("the running app did not take the link: {e}");
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    tracing::warn!("the running app does not answer");
}

#[cfg(not(unix))]
fn call(_data: &Path, _link: &str) {}

/// The link a later launch was given.
#[cfg(unix)]
fn hear(call: std::os::unix::net::UnixStream) -> Option<String> {
    /// A little more than the longest link read: a longer one is refused, not cut.
    const MOST: u64 = 17 * 1024;
    let mut link = String::new();
    let read = call
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .and_then(|()| call.take(MOST).read_to_string(&mut link));
    if let Err(e) = read {
        tracing::warn!("the link of a later launch was not read: {e}");
        return None;
    }
    Some(link).filter(|link| !link.is_empty())
}

impl Instance {
    /// Calls `launched` at each later launch, with its link.
    #[cfg(unix)]
    pub fn listen(self, launched: impl Fn(Option<String>) + Send + 'static) {
        let listen = move || {
            // By name: using `self.calls` alone would leave the lock out of the thread, and free it.
            let Self { _lock, calls } = self;
            for call in calls.incoming() {
                match call {
                    Ok(call) => launched(hear(call)),
                    Err(e) => return tracing::warn!("later launches are no longer heard: {e}"),
                }
            }
        };
        let thread = std::thread::Builder::new().name("instance".into());
        if let Err(e) = thread.spawn(listen) {
            tracing::warn!("later launches are not heard: {e}");
        }
    }

    #[cfg(not(unix))]
    pub fn listen(self, _launched: impl Fn(Option<String>) + Send + 'static) {
        // Keeps the lock until the app ends.
        std::mem::forget(self);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_calls_the_first() {
        let data = std::env::temp_dir().join(format!("soundfolk-instance-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let first = claim(&data, None).unwrap().expect("free");
        assert!(claim(&data, None).unwrap().is_none());
        first.calls.set_nonblocking(true).unwrap();
        assert!(first.calls.accept().is_ok());
        first.calls.set_nonblocking(false).unwrap();
        drop(first);

        // The socket left behind is no obstacle.
        let next = claim(&data, None).unwrap().expect("free again");
        let (said, launched) = std::sync::mpsc::channel();
        next.listen(move |link| said.send(link).unwrap());
        for link in [None, Some("soundfolk://s/#x"), None] {
            assert!(claim(&data, link).unwrap().is_none());
            let wait = std::time::Duration::from_secs(5);
            let heard = launched.recv_timeout(wait).expect("called");
            assert_eq!(heard.as_deref(), link);
        }
        std::fs::remove_dir_all(data).unwrap();
    }
}
