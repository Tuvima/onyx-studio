//! Running a job that needs the graphics card free (Auto-tune, "Share your speed"): stop the AI, do the job,
//! start the AI again. The AI is never left off silently: a failed stop still tries a start, and a failed start is
//! reported in plain words.

use crate::error::{OnyxError, Result};
use std::future::Future;

/// What the flow needs from the app: stop and start the AI, and say what it is doing.
#[async_trait::async_trait]
pub trait AiHost: Send + Sync {
    async fn stop(&self) -> Result<()>;
    async fn start(&self) -> Result<()>;
    /// Progress line for the current step (`"stopping"` or `"restarting"`).
    fn say(&self, _step: &str) {}
}

fn plain(e: &OnyxError) -> String {
    e.to_string()
}

/// Runs `job` with the AI stopped when `was_on`. Always tries to start it again afterwards, including when
/// stopping failed part-way or the job failed. If something went wrong the error says what, and (when the AI could
/// not be started) what to do next. A job that succeeded but could not restart the AI is still reported as an error,
/// since its result is saved by the job itself.
pub async fn with_ai_paused<T, F>(host: &dyn AiHost, was_on: bool, job: F) -> Result<T>
where
    F: Future<Output = Result<T>>,
{
    if !was_on {
        return job.await;
    }
    host.say("stopping");
    let stopped = host.stop().await;
    let outcome = match &stopped {
        Ok(()) => job.await,
        Err(e) => Err(OnyxError::Server(format!(
            "Your AI could not be stopped, so nothing was run ({}).",
            plain(e)
        ))),
    };
    host.say("restarting");
    let restarted = host.start().await;
    match (outcome, restarted) {
        (Ok(v), Ok(())) => Ok(v),
        (Ok(_), Err(r)) => Err(OnyxError::Server(format!(
            "That finished, but your AI could not be started again ({}). Press Start on the Dashboard.",
            plain(&r)
        ))),
        (Err(e), Ok(())) => Err(e),
        // Keep the job's own error kind (for example "cancelled") and add that the AI is still off.
        (Err(OnyxError::Cancelled), Err(r)) => Err(OnyxError::Server(format!(
            "It was cancelled, but your AI could not be started again ({}). Press Start on the Dashboard.",
            plain(&r)
        ))),
        (Err(e), Err(r)) => Err(OnyxError::Server(format!(
            "{} Also, your AI could not be started again ({}). Press Start on the Dashboard.",
            plain(&e),
            plain(&r)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        stop_fails: bool,
        start_fails: bool,
        log: Mutex<Vec<&'static str>>,
    }
    #[async_trait::async_trait]
    impl AiHost for Fake {
        async fn stop(&self) -> Result<()> {
            self.log.lock().unwrap().push("stop");
            if self.stop_fails {
                Err(OnyxError::Server("stuck".into()))
            } else {
                Ok(())
            }
        }
        async fn start(&self) -> Result<()> {
            self.log.lock().unwrap().push("start");
            if self.start_fails {
                Err(OnyxError::Server("no card".into()))
            } else {
                Ok(())
            }
        }
    }
    fn fake(stop_fails: bool, start_fails: bool) -> Fake {
        Fake { stop_fails, start_fails, log: Mutex::new(vec![]) }
    }

    #[tokio::test]
    async fn a_failed_stop_still_tries_to_start_and_skips_the_job() {
        let h = fake(true, false);
        let ran = Mutex::new(false);
        let r = with_ai_paused(&h, true, async {
            *ran.lock().unwrap() = true;
            Ok(1)
        })
        .await;
        assert!(r.unwrap_err().to_string().contains("could not be stopped"));
        assert!(!*ran.lock().unwrap());
        assert_eq!(*h.log.lock().unwrap(), ["stop", "start"]);
    }

    #[tokio::test]
    async fn a_failed_stop_and_start_say_so() {
        let h = fake(true, true);
        let e = with_ai_paused(&h, true, async { Ok(1) }).await.unwrap_err().to_string();
        assert!(e.contains("could not be stopped"), "{e}");
        assert!(e.contains("could not be started again"), "{e}");
    }

    #[tokio::test]
    async fn a_failed_job_restarts_and_a_failed_restart_is_reported() {
        let h = fake(false, false);
        let r: Result<i32> = with_ai_paused(&h, true, async { Err(OnyxError::Tool("boom".into())) }).await;
        assert!(r.unwrap_err().to_string().contains("boom"));
        assert_eq!(*h.log.lock().unwrap(), ["stop", "start"]);
        let h = fake(false, true);
        let e = with_ai_paused(&h, true, async { Ok(5) }).await.unwrap_err().to_string();
        assert!(e.contains("finished") && e.contains("could not be started again"), "{e}");
    }

    #[tokio::test]
    async fn an_ai_that_was_off_is_left_alone() {
        let h = fake(false, false);
        assert_eq!(with_ai_paused(&h, false, async { Ok(7) }).await.unwrap(), 7);
        assert!(h.log.lock().unwrap().is_empty());
    }
}
