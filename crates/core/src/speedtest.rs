//! P20: "Test my speed". Sends one fixed prompt to the running local model (never a cloud model), measures how
//! fast the answer is written, and keeps the last five results.

use crate::chat_stream::{ChatOptions, Delta, WireMessage, WireRole};
use crate::error::{OnyxError, Result};
use crate::providers::openai::Local;
use crate::providers::Provider;
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// The same prompt every time, so results can be compared. It asks for about 300 tokens (roughly 220 words).
pub const PROMPT: &str = "Write a friendly, flowing note of about 220 words describing a quiet morning at a lakeside cabin. \
Use plain prose only: no lists, no headings, and no preamble.";

/// How many results are kept.
pub const HISTORY_LEN: usize = 5;

/// Words per token used when the model does not give us a word count to measure (English prose).
const WORDS_PER_TOKEN: f64 = 0.75;

/// One finished speed test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedResult {
    /// When it ran (RFC 3339, UTC).
    pub date: String,
    /// The model that answered (as the server names it).
    pub model: String,
    /// The settings preset in use ("Custom" when it matches none).
    pub preset: String,
    pub tokens: u64,
    /// Seconds from the first words to the last.
    pub seconds: f64,
    pub tokens_per_second: f64,
    /// "About N words a second".
    pub words_per_second: f64,
}

/// The math of one test. `words` is how many words came back (0 when unknown, then 0.75 per token is used).
pub fn measure(tokens: u64, seconds: f64, words: u64) -> (f64, f64) {
    let secs = seconds.max(0.001);
    let tok_s = tokens as f64 / secs;
    let words = if words > 0 {
        words as f64
    } else {
        tokens as f64 * WORDS_PER_TOKEN
    };
    (tok_s, words / secs)
}

fn history_file(app_dir: &Path) -> PathBuf {
    app_dir.join("config").join("speed-tests.json")
}

/// The saved results, newest first.
pub fn load_history(app_dir: &Path) -> Result<Vec<SpeedResult>> {
    load_json(&history_file(app_dir))
}

/// Saves a result at the front and keeps only the last five.
pub fn record_result(app_dir: &Path, result: SpeedResult) -> Result<Vec<SpeedResult>> {
    let mut all = load_history(app_dir)?;
    all.insert(0, result);
    all.truncate(HISTORY_LEN);
    save_json(&history_file(app_dir), &all)?;
    Ok(all)
}

static RUNNING: AtomicBool = AtomicBool::new(false);

struct RunGuard;
impl Drop for RunGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Runs the test against the local server at `base` (for example `http://127.0.0.1:8080`) and returns the result
/// without saving it. Only the local server is ever used.
pub async fn run_speed_test(
    base: &str,
    key: &str,
    model: &str,
    preset: &str,
    cancel: &CancellationToken,
) -> Result<SpeedResult> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err(OnyxError::Invalid(
            "A speed test is already running.".into(),
        ));
    }
    let _guard = RunGuard;
    let provider = Local::new(base);
    let model_name = if model.is_empty() {
        provider
            .list_models(key)
            .await?
            .into_iter()
            .next()
            .map(|m| m.id)
            .ok_or_else(|| OnyxError::Server("Your AI isn't running. Start it first.".into()))?
    } else {
        model.to_string()
    };
    let wire = vec![WireMessage::text(WireRole::User, PROMPT)];
    // "none" is how Onyx Studio asks Basalt not to think (the chat's Thinking: Off).
    let options = ChatOptions {
        reasoning_effort: Some("none".into()),
        temperature: Some(0.7),
        ..Default::default()
    };
    struct Acc {
        first: Option<Instant>,
        text: String,
        pieces: u64,
    }
    let acc = Mutex::new(Acc {
        first: None,
        text: String::new(),
        pieces: 0,
    });
    let outcome = provider
        .stream_chat(
            key,
            &model_name,
            &wire,
            &options,
            &|d: Delta| {
                let mut a = acc.lock().unwrap();
                if a.first.is_none() && !d.text.is_empty() {
                    a.first = Some(Instant::now());
                }
                if !d.text.is_empty() {
                    a.pieces += 1;
                    a.text.push_str(&d.text);
                }
            },
            cancel,
        )
        .await?;
    let a = acc.lock().unwrap();
    let first = a.first.ok_or_else(|| {
        OnyxError::Provider(
            "The AI sent back no words, so there is nothing to measure. Try again.".into(),
        )
    })?;
    let seconds = first.elapsed().as_secs_f64();
    let tokens = outcome.tokens.unwrap_or(a.pieces);
    if tokens < 10 {
        return Err(OnyxError::Provider(
            "The AI's answer was too short to measure. Try again.".into(),
        ));
    }
    let words = a.text.split_whitespace().count() as u64;
    let (tokens_per_second, words_per_second) = measure(tokens, seconds, words);
    Ok(SpeedResult {
        date: chrono_like_now(),
        model: model_name,
        preset: preset.to_string(),
        tokens,
        seconds,
        tokens_per_second,
        words_per_second,
    })
}

fn chrono_like_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// The "already running" flag is shared, so the tests that start a run take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn result(n: u64) -> SpeedResult {
        SpeedResult {
            date: format!("2026-12-0{n}T10:00:00Z"),
            model: "qwen4".into(),
            preset: "Recommended".into(),
            tokens: 300,
            seconds: 1.5,
            tokens_per_second: 200.0,
            words_per_second: 150.0,
        }
    }

    #[test]
    fn the_math() {
        // 300 tokens in 1.5 s = 200 tok/s; 225 words in 1.5 s = 150 words/s.
        let (t, w) = measure(300, 1.5, 225);
        assert!((t - 200.0).abs() < 1e-9 && (w - 150.0).abs() < 1e-9);
        // Without a word count, 0.75 words per token.
        let (_, w) = measure(300, 1.5, 0);
        assert!((w - 150.0).abs() < 1e-9);
        // A zero time never divides by zero.
        assert!(measure(10, 0.0, 5).0.is_finite());
    }

    #[test]
    fn keeps_the_last_five_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_history(dir.path()).unwrap().is_empty());
        for n in 1..=7 {
            record_result(dir.path(), result(n)).unwrap();
        }
        let all = load_history(dir.path()).unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!(all[0].date, "2026-12-07T10:00:00Z");
        assert_eq!(all[4].date, "2026-12-03T10:00:00Z");
        let v = serde_json::to_value(&all[0]).unwrap();
        assert!(v.get("tokensPerSecond").is_some() && v.get("wordsPerSecond").is_some());
    }

    fn sse(tokens: usize) -> String {
        let mut body = String::new();
        for i in 0..tokens {
            body.push_str(&format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"w{i} \"}}}}]}}\n\n"
            ));
        }
        body.push_str(&format!(
            "data: {{\"choices\":[],\"usage\":{{\"completion_tokens\":{tokens}}}}}\n\ndata: [DONE]\n\n"
        ));
        body
    }

    #[tokio::test]
    async fn measures_a_mocked_stream_asks_for_no_thinking_and_uses_only_the_local_server() {
        let _turn = TURN.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(body_partial_json(serde_json::json!({
                "model": "qwen4",
                "stream": true,
                "reasoning_effort": "none"
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse(300))
                    .set_delay(std::time::Duration::from_millis(0)),
            )
            .mount(&server)
            .await;
        let r = run_speed_test(
            &server.uri(),
            "",
            "qwen4",
            "Recommended",
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(r.tokens, 300);
        assert_eq!(r.model, "qwen4");
        assert_eq!(r.preset, "Recommended");
        // The numbers follow from the measured time: tokens / seconds, and the 300 one-word pieces.
        assert!(r.seconds > 0.0);
        assert!((r.tokens_per_second - 300.0 / r.seconds.max(0.001)).abs() < 1e-6);
        assert!((r.words_per_second - 300.0 / r.seconds.max(0.001)).abs() < 1e-6);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        // The guard is released afterwards, so the next test can run.
        assert!(!RUNNING.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn an_empty_or_failed_answer_is_a_plain_error() {
        let _turn = TURN.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string("data: [DONE]\n\n"),
            )
            .mount(&server)
            .await;
        let err = run_speed_test(
            &server.uri(),
            "",
            "qwen4",
            "Custom",
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.message().contains("no words"));
        assert!(!RUNNING.load(Ordering::SeqCst));
    }
}
