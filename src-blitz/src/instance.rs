// SPDX-License-Identifier: MPL-2.0
//! One app at a time on its data: a second launch opens the window of the first and ends.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// Held for the life of the app.
pub struct Instance {
    _lock: File,
    #[cfg(unix)]
    calls: std::os::unix::net::UnixListener,
}

/// Takes the data folder, or calls the app that has it and returns `None`.
pub fn claim(data: &Path) -> io::Result<Option<Instance>> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            call(data);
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
fn call(data: &Path) {
    // The first app may be between its lock and its socket.
    for _ in 0..20 {
        if std::os::unix::net::UnixStream::connect(data.join(SOCKET)).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    tracing::warn!("the running app does not answer");
}

#[cfg(not(unix))]
fn call(_data: &Path) {}

impl Instance {
    /// Calls `launched` at each later launch.
    #[cfg(unix)]
    pub fn listen(self, launched: impl Fn() + Send + 'static) {
        let listen = move || {
            // By name: using `self.calls` alone would leave the lock out of the thread, and free it.
            let Self { _lock, calls } = self;
            for call in calls.incoming() {
                match call {
                    Ok(_) => launched(),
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
    pub fn listen(self, _launched: impl Fn() + Send + 'static) {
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
        let first = claim(&data).unwrap().expect("free");
        assert!(claim(&data).unwrap().is_none());
        first.calls.set_nonblocking(true).unwrap();
        assert!(first.calls.accept().is_ok());
        first.calls.set_nonblocking(false).unwrap();
        drop(first);

        // The socket left behind is no obstacle.
        let next = claim(&data).unwrap().expect("free again");
        let (said, launched) = std::sync::mpsc::channel();
        next.listen(move || said.send(()).unwrap());
        for _ in 0..2 {
            assert!(claim(&data).unwrap().is_none());
            let wait = std::time::Duration::from_secs(5);
            launched.recv_timeout(wait).expect("called");
        }
        std::fs::remove_dir_all(data).unwrap();
    }
}
