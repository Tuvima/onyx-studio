//! Speaking instead of typing (P43). Speech is turned into text **on this computer** with whisper.cpp (through
//! the `whisper-rs` crate, CPU only): no audio ever goes to a cloud service and Onyx Studio never sends anything
//! to a speech service. The small multilingual "base" model (about 150 MB) is downloaded once, from Hugging Face
//! only, and is used only if its SHA-256 matches the value pinned below.
//!
//! The screen records the microphone while the button is held, turns it into 16 kHz mono 16-bit samples and
//! hands those over; the text goes into the message box for the person to read before sending. Phones do not
//! run whisper (see `available`): the microphone button is hidden there.

use crate::error::{OnyxError, Result};
use crate::{Progress, ProgressFn};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// The model file (whisper.cpp "base", multilingual) and where it comes from.
pub const MODEL_FILE: &str = "ggml-base.bin";
/// Path below the Hugging Face address.
pub const MODEL_PATH: &str = "ggerganov/whisper.cpp/resolve/main/ggml-base.bin";
/// Exact size of the file, in bytes (checked while downloading and again at the end).
pub const MODEL_BYTES: u64 = 147_951_465;
/// SHA-256 of the file as listed by Hugging Face for `ggerganov/whisper.cpp` (checked 2026-12-18). A download
/// whose SHA-256 differs is deleted and refused.
pub const MODEL_SHA256: &str = "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe";
/// Longest recording handed over (two minutes at 16 kHz, 16-bit mono).
pub const MAX_SAMPLES: usize = 16_000 * 120;

/// What the screens need to know about speaking instead of typing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    /// False on phones: this build cannot turn speech into text, so the microphone button is hidden.
    pub available: bool,
    /// The speech model is on this computer and was checked.
    pub model_ready: bool,
    pub model_bytes: u64,
}

/// True when this build can turn speech into text (computers, not phones).
pub fn available() -> bool {
    cfg!(not(any(target_os = "android", target_os = "ios")))
}

fn model_dir(app: &Path) -> PathBuf {
    app.join("speech")
}

/// Where the model lives once downloaded.
pub fn model_path(app: &Path) -> PathBuf {
    model_dir(app).join(MODEL_FILE)
}

/// Whether the model is on this computer (its size matches; its SHA-256 was checked when it was downloaded).
pub fn status(app: &Path) -> SpeechStatus {
    let ready = std::fs::metadata(model_path(app)).is_ok_and(|m| m.len() == MODEL_BYTES);
    SpeechStatus {
        available: available(),
        model_ready: ready,
        model_bytes: MODEL_BYTES,
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Downloads the model from Hugging Face (or, in tests, from `base`), checking size and SHA-256.
pub async fn download_model(app: &Path, progress: ProgressFn<'_>) -> Result<()> {
    download_checked(
        app,
        crate::catalog::HF_BASE,
        MODEL_SHA256,
        MODEL_BYTES,
        progress,
    )
    .await
}

/// True for Hugging Face's own addresses (`huggingface.co`, its subdomains and `*.hf.co`, where its files are
/// stored). The download may be redirected only there.
pub fn is_hf_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "huggingface.co" || h.ends_with(".huggingface.co") || h == "hf.co" || h.ends_with(".hf.co")
}

/// A client for the model download that follows redirects only to Hugging Face (or, in tests, the same host it
/// started on), over HTTPS when it started on HTTPS, and at most five times.
fn download_client(start: &str) -> Result<reqwest::Client> {
    let start = reqwest::Url::parse(start).map_err(|_| OnyxError::Invalid("The download address isn't valid.".into()))?;
    let (start_host, start_https) = (start.host_str().unwrap_or("").to_string(), start.scheme() == "https");
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        let url = attempt.url();
        let host = url.host_str().unwrap_or("");
        let host_ok = is_hf_host(host) || host == start_host;
        let scheme_ok = url.scheme() == "https" || (!start_https && url.scheme() == "http");
        if attempt.previous().len() >= 5 {
            attempt.error("too many redirects")
        } else if host_ok && scheme_ok {
            attempt.follow()
        } else {
            attempt.error("the speech model download was sent somewhere other than Hugging Face")
        }
    });
    Ok(reqwest::Client::builder()
        .user_agent(format!("OnyxStudio/{}", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .build()?)
}

pub(crate) async fn download_checked(
    app: &Path,
    base: &str,
    sha256: &str,
    bytes: u64,
    progress: ProgressFn<'_>,
) -> Result<()> {
    // Never download what cannot be checked.
    if !is_sha256(sha256) {
        return Err(OnyxError::Invalid(
            "The speech model can't be downloaded because its checksum isn't known.".into(),
        ));
    }
    let dest = model_dir(app).join(MODEL_FILE);
    std::fs::create_dir_all(model_dir(app))?;
    let part = dest.with_extension("bin.part");
    let _ = std::fs::remove_file(&part);
    let url = format!("{}/{MODEL_PATH}", base.trim_end_matches('/'));
    progress(Progress::new(
        "speech",
        "download",
        0,
        bytes,
        "Downloading the speech model…",
    ));
    let client = download_client(&url)?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| OnyxError::Network(format!("Couldn't reach Hugging Face: {e}")))?;
    if !resp.status().is_success() {
        return Err(OnyxError::Network(format!(
            "Hugging Face answered {} for the speech model.",
            resp.status()
        )));
    }
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut file = tokio::fs::File::create(&part).await?;
    let mut stream = resp.bytes_stream();
    let mut failed: Option<OnyxError> = None;
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(c) => {
                done += c.len() as u64;
                if done > bytes {
                    failed = Some(OnyxError::Invalid(
                        "The speech model is bigger than expected, so it was thrown away.".into(),
                    ));
                    break;
                }
                hasher.update(&c);
                if let Err(e) = file.write_all(&c).await {
                    failed = Some(e.into());
                    break;
                }
                progress(Progress::new(
                    "speech",
                    "download",
                    done,
                    bytes,
                    "Downloading the speech model…",
                ));
            }
            Err(e) => {
                failed = Some(OnyxError::Network(format!("The download stopped: {e}")));
                break;
            }
        }
    }
    if let Err(e) = file.flush().await {
        failed.get_or_insert(e.into());
    }
    drop(file);
    if failed.is_none() && done != bytes {
        failed = Some(OnyxError::Invalid(
            "The speech model arrived incomplete, so it was thrown away. Try again.".into(),
        ));
    }
    if failed.is_none() && !hex::encode(hasher.finalize()).eq_ignore_ascii_case(sha256) {
        failed = Some(OnyxError::Invalid(
            "The speech model didn't match its checksum, so it was thrown away and not used."
                .into(),
        ));
    }
    if let Some(e) = failed {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &dest)?;
    progress(Progress::new(
        "speech",
        "done",
        bytes,
        bytes,
        "The speech model is ready.",
    ));
    Ok(())
}

/// Removes the downloaded model (frees about 150 MB).
pub fn remove_model(app: &Path) -> Result<()> {
    match std::fs::remove_file(model_path(app)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Reads little-endian 16-bit mono samples into floats between -1 and 1.
pub fn pcm16_to_f32(bytes: &[u8]) -> Result<Vec<f32>> {
    if !bytes.len().is_multiple_of(2) {
        return Err(OnyxError::Invalid("The recording wasn't valid.".into()));
    }
    if bytes.len() / 2 > MAX_SAMPLES {
        return Err(OnyxError::Invalid(
            "That recording is too long. Speak for up to two minutes at a time.".into(),
        ));
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect())
}

/// Turns a recording (16 kHz, mono, 16-bit little-endian samples) into text, on this computer.
/// `language` is a short code such as `en`; `None` lets the model recognise it.
pub async fn transcribe(app: &Path, pcm: Vec<u8>, language: Option<String>) -> Result<String> {
    let audio = pcm16_to_f32(&pcm)?;
    if audio.len() < 1600 {
        return Err(OnyxError::Invalid(
            "That was too short to hear. Hold the button a little longer.".into(),
        ));
    }
    if !status(app).model_ready {
        return Err(OnyxError::NotFound(
            "The speech model isn't on this computer yet. Download it first.".into(),
        ));
    }
    let model = model_path(app);
    tokio::task::spawn_blocking(move || run_whisper(&model, &audio, language.as_deref()))
        .await
        .map_err(|_| OnyxError::Tool("Speech recognition stopped unexpectedly.".into()))?
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn run_whisper(model: &Path, audio: &[f32], language: Option<&str>) -> Result<String> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    let fail = |_| {
        OnyxError::Tool(
            "Speech recognition couldn't start. Download the speech model again.".into(),
        )
    };
    let mut cp = WhisperContextParameters::default();
    // CPU by default: no graphics card or CUDA toolkit is needed.
    cp.use_gpu(false);
    let ctx = WhisperContext::new_with_params(model, cp).map_err(fail)?;
    let mut state = ctx.create_state().map_err(fail)?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(language.filter(|l| !l.is_empty()).or(Some("auto")));
    params.set_translate(false);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    params.set_n_threads(threads as i32);
    state
        .full(params, audio)
        .map_err(|_| OnyxError::Tool("Speech recognition failed. Try again.".into()))?;
    let mut text = String::new();
    for seg in state.as_iter() {
        text.push_str(
            &seg.to_str_lossy()
                .map_err(|_| OnyxError::Tool("Speech recognition failed. Try again.".into()))?,
        );
    }
    Ok(text.trim().to_string())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn run_whisper(_model: &Path, _audio: &[f32], _language: Option<&str>) -> Result<String> {
    Err(OnyxError::Unsupported(
        "Speaking instead of typing isn't available on phones yet.".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sha(b: &[u8]) -> String {
        hex::encode(Sha256::digest(b))
    }

    #[test]
    fn the_pinned_checksum_is_a_real_sha256() {
        assert!(is_sha256(MODEL_SHA256));
        assert!(!is_sha256("TODO"));
        assert!(!is_sha256(""));
    }

    #[tokio::test]
    async fn model_download_is_verified_by_sha256() {
        let body = vec![7u8; 4096];
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/{MODEL_PATH}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        download_checked(dir.path(), &server.uri(), &sha(&body), 4096, &|_| {})
            .await
            .unwrap();
        assert_eq!(std::fs::read(model_path(dir.path())).unwrap(), body);
        assert!(!dir.path().join("speech/ggml-base.bin.part").exists());
    }

    #[tokio::test]
    async fn a_wrong_checksum_is_refused_and_nothing_is_kept() {
        let body = vec![7u8; 4096];
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let e = download_checked(
            dir.path(),
            &server.uri(),
            &sha(b"something else"),
            4096,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        assert!(!model_path(dir.path()).exists());
        assert!(!dir.path().join("speech/ggml-base.bin.part").exists());
        assert!(!status(dir.path()).model_ready);
    }

    #[tokio::test]
    async fn a_download_with_no_known_checksum_is_refused_before_any_request() {
        let dir = tempfile::tempdir().unwrap();
        // The address does not exist: reaching it would be a network error, not this message.
        let e = download_checked(dir.path(), "http://127.0.0.1:1", "", 10, &|_| {})
            .await
            .unwrap_err();
        assert!(e.to_string().contains("checksum isn't known"), "{e}");
    }

    #[tokio::test]
    async fn a_short_or_oversized_file_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1u8; 100]))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        for expected in [200u64, 50] {
            let e = download_checked(
                dir.path(),
                &server.uri(),
                &sha(&[1u8; 100]),
                expected,
                &|_| {},
            )
            .await
            .unwrap_err();
            assert_eq!(e.code(), "invalid");
            assert!(!model_path(dir.path()).exists());
        }
    }

    /// The download follows Hugging Face's redirects to its file storage, but never to another host; the
    /// partial file is deleted.
    #[tokio::test]
    async fn the_download_is_never_redirected_away_from_hugging_face() {
        let elsewhere = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8; 4096]))
            .mount(&elsewhere)
            .await;
        let server = MockServer::start().await;
        // `localhost` is another host name than the `127.0.0.1` the download started on.
        let away = format!("http://localhost:{}/x.bin", elsewhere.address().port());
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", away.as_str()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let e = download_checked(dir.path(), &server.uri(), &sha(&[7u8; 4096]), 4096, &|_| {})
            .await
            .unwrap_err();
        assert_eq!(e.code(), "network", "{e}");
        assert!(elsewhere.received_requests().await.unwrap().is_empty(), "nothing was fetched elsewhere");
        assert!(!model_path(dir.path()).exists());
        assert!(!dir.path().join("speech/ggml-base.bin.part").exists());
        for (h, ok) in [
            ("huggingface.co", true),
            ("cdn-lfs.huggingface.co", true),
            ("cas-bridge.xethub.hf.co", true),
            ("HF.CO", true),
            ("evilhuggingface.co", false),
            ("huggingface.co.evil.com", false),
            ("hf.co.example", false),
        ] {
            assert_eq!(is_hf_host(h), ok, "{h}");
        }
    }

    #[test]
    fn recordings_are_read_and_limited() {
        assert_eq!(pcm16_to_f32(&[0, 0, 0, 0x40]).unwrap(), vec![0.0, 0.5]);
        assert!(pcm16_to_f32(&[1]).is_err());
        assert!(pcm16_to_f32(&vec![0u8; (MAX_SAMPLES + 1) * 2]).is_err());
    }

    #[tokio::test]
    async fn transcribing_needs_the_model_and_enough_sound() {
        let dir = tempfile::tempdir().unwrap();
        let short = transcribe(dir.path(), vec![0u8; 100], None)
            .await
            .unwrap_err();
        assert!(short.to_string().contains("too short"));
        let none = transcribe(dir.path(), vec![0u8; 16_000 * 2], None)
            .await
            .unwrap_err();
        assert_eq!(none.code(), "not-found");
    }

    #[test]
    fn status_and_removal_follow_the_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!status(dir.path()).model_ready);
        std::fs::create_dir_all(model_dir(dir.path())).unwrap();
        std::fs::write(model_path(dir.path()), b"short").unwrap();
        assert!(!status(dir.path()).model_ready, "wrong size is not ready");
        remove_model(dir.path()).unwrap();
        remove_model(dir.path()).unwrap();
        assert!(!model_path(dir.path()).exists());
    }
}
