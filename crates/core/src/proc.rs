//! Starting other programs, with one retry rule for a known operating-system hiccup.
//!
//! On Linux and macOS, starting a program can fail with "Text file busy" (ETXTBSY) when the program file was
//! written a moment ago and another thread starting a process still holds a copy of the open file. Antivirus
//! tools can cause the same on Windows-like setups by briefly holding a new file. It clears on its own within
//! milliseconds, so the start is tried again a few times. Every other error is returned at once.

use std::io;
use std::process::{Child, ExitStatus, Output};
use std::time::Duration;

/// How many times a start is tried in all.
const TRIES: u32 = 10;

/// The wait before try number `n` (1-based), growing from 10 ms to 50 ms.
fn backoff(n: u32) -> Duration {
    Duration::from_millis((10 * n as u64).min(50))
}

/// True only for "Text file busy" (never on Windows, where that code means something else).
pub fn is_text_file_busy(e: &io::Error) -> bool {
    cfg!(unix) && e.raw_os_error() == Some(26)
}

/// Runs `f`, and runs it again (up to 10 tries in all) only while it fails with "Text file busy".
pub fn retry_busy<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut n = 1;
    loop {
        match f() {
            Err(e) if is_text_file_busy(&e) && n < TRIES => {
                std::thread::sleep(backoff(n));
                n += 1;
            }
            other => return other,
        }
    }
}

/// Like [`retry_busy`] for work that waits (the pause does not block other tasks).
pub async fn retry_busy_async<T, F, Fut>(mut f: F) -> io::Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = io::Result<T>>,
{
    let mut n = 1;
    loop {
        match f().await {
            Err(e) if is_text_file_busy(&e) && n < TRIES => {
                tokio::time::sleep(backoff(n)).await;
                n += 1;
            }
            other => return other,
        }
    }
}

/// `Command::spawn` that survives "Text file busy".
pub fn spawn_std(cmd: &mut std::process::Command) -> io::Result<Child> {
    retry_busy(|| cmd.spawn())
}

/// `Command::output` that survives "Text file busy".
pub fn output_std(cmd: &mut std::process::Command) -> io::Result<Output> {
    retry_busy(|| cmd.output())
}

/// `Command::status` that survives "Text file busy".
pub fn status_std(cmd: &mut std::process::Command) -> io::Result<ExitStatus> {
    retry_busy(|| cmd.status())
}

/// `tokio::process::Command::spawn` that survives "Text file busy" (the pause between tries is a short block,
/// at most 0.3 s in all, since spawning itself is not async).
pub fn spawn(cmd: &mut tokio::process::Command) -> io::Result<tokio::process::Child> {
    retry_busy(|| cmd.spawn())
}

/// `tokio::process::Command::output` that survives "Text file busy".
pub async fn output(cmd: &mut tokio::process::Command) -> io::Result<Output> {
    let mut n = 1;
    loop {
        match cmd.output().await {
            Err(e) if is_text_file_busy(&e) && n < TRIES => {
                tokio::time::sleep(backoff(n)).await;
                n += 1;
            }
            other => return other,
        }
    }
}

/// `tokio::process::Command::status` that survives "Text file busy".
pub async fn status(cmd: &mut tokio::process::Command) -> io::Result<ExitStatus> {
    let mut n = 1;
    loop {
        match cmd.status().await {
            Err(e) if is_text_file_busy(&e) && n < TRIES => {
                tokio::time::sleep(backoff(n)).await;
                n += 1;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> io::Error {
        io::Error::from_raw_os_error(26)
    }

    #[cfg(unix)]
    #[test]
    fn a_busy_file_is_tried_again_until_it_works() {
        let mut calls = 0;
        let r = retry_busy(|| {
            calls += 1;
            if calls < 4 {
                Err(busy())
            } else {
                Ok(calls)
            }
        });
        assert_eq!(r.unwrap(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_stays_busy_gives_up_after_ten_tries() {
        let mut calls = 0;
        let r: io::Result<()> = retry_busy(|| {
            calls += 1;
            Err(busy())
        });
        assert_eq!(calls, 10);
        assert!(is_text_file_busy(&r.unwrap_err()));
    }

    #[test]
    fn other_errors_are_returned_at_once() {
        let mut calls = 0;
        let r: io::Result<()> = retry_busy(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        assert_eq!(calls, 1);
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_waiting_version_retries_the_same_way() {
        let mut calls = 0;
        let r = retry_busy_async(|| {
            calls += 1;
            let c = calls;
            async move {
                if c < 3 {
                    Err(busy())
                } else {
                    Ok(c)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn code_26_is_never_retried_on_windows() {
        let mut calls = 0;
        let _: io::Result<()> = retry_busy(|| {
            calls += 1;
            Err(busy())
        });
        assert_eq!(calls, 1);
    }
}
