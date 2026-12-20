//! P28: Hugging Face facts and the model card for the Models detail pane.
//!
//! Reads `GET /api/models/<repo>` (downloads, likes, last updated, licence, parameters, base model, tags) and the
//! model card (`<repo>/raw/main/README.md`). Both only from huggingface.co (an allowed host). Results are kept for
//! 24 hours in `<app data>/config/hf-details/`; when the PC is offline an older copy is used, and when there is
//! none the screen shows the catalog text instead.

use crate::catalog::{abilities_from_hf, parse_hf_link, Ability, HF_BASE};
use crate::error::{HfTrouble, OnyxError, Result};
use crate::secrets::{hf_token, SecretStore};
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How long fetched facts stay fresh.
pub const HF_CACHE_SECS: u64 = 24 * 60 * 60;
/// A model card longer than this is cut (the screen shows the start).
pub const MAX_CARD_BYTES: usize = 200_000;

/// The Hugging Face facts about one repository, in plain fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfInfo {
    pub repo: String,
    pub downloads: Option<u64>,
    pub likes: Option<u64>,
    /// RFC 3339 time of the last change.
    pub last_modified: Option<String>,
    pub license: Option<String>,
    /// Number of parameters, when Hugging Face knows it.
    pub parameters: Option<u64>,
    /// The model this one was made from, e.g. "Qwen/Qwen4-35B-A3B".
    pub base_model: Option<String>,
    /// Hugging Face's task in its own words, e.g. "Image-Text-to-Text".
    pub task: Option<String>,
    /// Abilities read from Hugging Face's own tags.
    pub abilities: Vec<Ability>,
}

/// What the detail pane gets: the facts and the card, either of which may be missing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfDetails {
    pub info: Option<HfInfo>,
    /// The model card as Markdown (front matter removed). The screen sanitises it before showing it.
    pub card: Option<String>,
    /// Seconds since 1970 when this was fetched.
    pub fetched_at: u64,
    /// True when the PC could not reach Hugging Face and this is an older copy.
    pub stale: bool,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Turns Hugging Face's `pipeline_tag` ("image-text-to-text") into its display words ("Image-Text-to-Text").
pub fn task_words(tag: &str) -> String {
    tag.split('-')
        .enumerate()
        .map(|(i, w)| match w {
            "to" => "to".to_string(),
            _ if i == 0 || w.len() > 2 => {
                let mut c = w.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            }
            _ => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join("-")
        .replace("Text-Generation", "Text Generation")
}

/// Parses the answer of `GET /api/models/<repo>`.
pub fn parse_model_info(repo: &str, json: &[u8]) -> Result<HfInfo> {
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Raw {
        downloads: Option<u64>,
        likes: Option<u64>,
        last_modified: Option<String>,
        #[serde(rename = "pipeline_tag")]
        pipeline_tag: Option<String>,
        tags: Vec<String>,
        card_data: serde_json::Value,
        safetensors: serde_json::Value,
    }
    let raw: Raw = serde_json::from_slice(json)
        .map_err(|_| OnyxError::Invalid("Hugging Face sent something we couldn't read.".into()))?;

    let card_str = |key: &str| match &raw.card_data[key] {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Array(a) => a.iter().find_map(|v| v.as_str().map(String::from)),
        _ => None,
    };
    let tag_value = |prefix: &str| {
        raw.tags
            .iter()
            .find_map(|t| t.strip_prefix(prefix).map(String::from))
    };
    let license = card_str("license").or_else(|| tag_value("license:"));
    let base_model = card_str("base_model").or_else(|| base_from_tags(&raw.tags));
    let parameters = raw.safetensors["total"].as_u64();
    let task = raw.pipeline_tag.as_deref().map(task_words);
    Ok(HfInfo {
        repo: repo.to_string(),
        downloads: raw.downloads,
        likes: raw.likes,
        last_modified: raw.last_modified,
        license,
        parameters,
        base_model,
        task,
        abilities: abilities_from_hf(raw.pipeline_tag.as_deref(), &raw.tags),
    })
}

/// The model a repository was made from, from Hugging Face's tags ("base_model:quantized:Qwen/X" and
/// "base_model:Qwen/X" both appear).
pub fn base_from_tags(tags: &[String]) -> Option<String> {
    tags.iter().find_map(|t| {
        let rest = t.strip_prefix("base_model:")?;
        let rest = rest.rsplit(':').next().unwrap_or(rest);
        rest.contains('/').then(|| rest.to_string())
    })
}

/// P37: one repository in a Hugging Face search answer (`GET /api/models?search=…`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfSearchHit {
    /// "owner/name".
    pub repo: String,
    /// Who uploaded it (the part before the slash).
    pub uploader: String,
    pub downloads: Option<u64>,
    pub likes: Option<u64>,
    pub last_modified: Option<String>,
    /// The model it was made from, when its tags say.
    #[serde(default)]
    pub base_model: Option<String>,
}

/// Parses the answer of a Hugging Face model search. Entries without a usable "owner/name" are dropped.
pub fn parse_search_results(json: &[u8]) -> Result<Vec<HfSearchHit>> {
    #[derive(Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Raw {
        id: String,
        #[serde(rename = "modelId")]
        model_id: String,
        downloads: Option<u64>,
        likes: Option<u64>,
        last_modified: Option<String>,
        private: bool,
        gated: serde_json::Value,
        tags: Vec<String>,
    }
    let raw: Vec<Raw> = serde_json::from_slice(json)
        .map_err(|_| OnyxError::Invalid("Hugging Face sent something we couldn't read.".into()))?;
    Ok(raw
        .into_iter()
        .filter_map(|r| {
            let repo = if r.id.is_empty() { r.model_id } else { r.id };
            // Private and gated repositories can't be downloaded without terms the person has not accepted here.
            let gated = !matches!(r.gated, serde_json::Value::Null | serde_json::Value::Bool(false));
            if r.private || gated {
                return None;
            }
            let link = parse_hf_link(&format!("{HF_BASE}/{repo}"))?;
            if link.repo != repo {
                return None;
            }
            let uploader = repo.split('/').next().unwrap_or_default().to_string();
            Some(HfSearchHit {
                repo,
                uploader,
                downloads: r.downloads,
                likes: r.likes,
                last_modified: r.last_modified,
                base_model: base_from_tags(&r.tags),
            })
        })
        .collect())
}

/// What an HTTP status from Hugging Face means for the details screen: None for success.
pub fn trouble_for_status(status: u16) -> Option<HfTrouble> {
    match status {
        200..=299 => None,
        404 | 410 => Some(HfTrouble::Removed),
        401 | 403 => Some(HfTrouble::SignIn),
        // 429 (too many requests), 5xx and anything else unexpected: Hugging Face's side, worth another try.
        _ => Some(HfTrouble::Busy),
    }
}

/// Removes the YAML block (`---` … `---`) at the top of a model card and cuts very long cards.
pub fn strip_front_matter(readme: &str) -> String {
    let text = readme.trim_start_matches('\u{feff}');
    let body = match text.strip_prefix("---") {
        Some(rest) if rest.starts_with('\n') || rest.starts_with("\r\n") => {
            match rest.find("\n---") {
                Some(end) => {
                    let after = &rest[end + 4..];
                    after.split_once('\n').map(|(_, b)| b).unwrap_or("")
                }
                None => text,
            }
        }
        _ => text,
    };
    let body = body.trim();
    if body.len() <= MAX_CARD_BYTES {
        return body.to_string();
    }
    let mut cut = MAX_CARD_BYTES;
    while !body.is_char_boundary(cut) {
        cut -= 1;
    }
    body[..cut].to_string()
}

fn cache_file(app_dir: &Path, repo: &str) -> PathBuf {
    app_dir
        .join("config")
        .join("hf-details")
        .join(format!("{}.json", repo.replace('/', "__")))
}

/// Downloads and last change of a repository from the copy the model page saved (never asks the network).
pub fn cached_stats(app_dir: &Path, repo: &str) -> Option<crate::catalog::RepoStats> {
    let d: HfDetails = load_json::<Option<HfDetails>>(&cache_file(app_dir, repo)).ok()??;
    let i = d.info?;
    Some(crate::catalog::RepoStats {
        downloads: i.downloads,
        updated: i.last_modified,
        base_model: i.base_model,
    })
}

/// Fetches and caches the details of Hugging Face repositories.
pub struct HfService {
    pub app_dir: PathBuf,
    /// `https://huggingface.co`; a field so tests can point it at a local server.
    pub base: String,
    secrets: Arc<dyn SecretStore>,
    client: reqwest::Client,
}

impl HfService {
    /// A service using the real Hugging Face.
    pub fn new(app_dir: PathBuf, secrets: Arc<dyn SecretStore>) -> Result<Self> {
        Ok(HfService {
            app_dir,
            base: HF_BASE.into(),
            secrets,
            client: crate::release::http_client()?,
        })
    }

    async fn get(&self, url: &str) -> Result<reqwest::Response> {
        let mut req = self.client.get(url);
        if let Some(t) = hf_token(self.secrets.as_ref()) {
            req = req.bearer_auth(t);
        }
        Ok(req.send().await?.error_for_status()?)
    }

    /// The facts and card of `repo` ("owner/name"). A copy under 24 hours old is used as it is; otherwise
    /// Hugging Face is asked, and on any network trouble the older copy (marked `stale`) is returned.
    /// With no copy and no network the error says so, and the screen falls back to the catalog text.
    pub async fn details(&self, repo: &str) -> Result<HfDetails> {
        // The whole input must be exactly "owner/name": extra segments ("a/b/..\x"), queries or fragments would
        // reach the cache file name (where `\` is a folder separator on Windows) and the request path.
        if parse_hf_link(&format!("{HF_BASE}/{repo}")).is_none_or(|l| l.repo != repo) {
            return Err(OnyxError::Invalid(
                "That isn't a Hugging Face model.".into(),
            ));
        }
        let path = cache_file(&self.app_dir, repo);
        let cached: Option<HfDetails> = load_json::<Option<HfDetails>>(&path).unwrap_or(None);
        if let Some(c) = &cached {
            if now_secs().saturating_sub(c.fetched_at) < HF_CACHE_SECS {
                return Ok(c.clone());
            }
        }
        match self.fetch(repo).await {
            Ok(fresh) => {
                let _ = save_json(&path, &Some(fresh.clone()));
                Ok(fresh)
            }
            // A removed repository or one that needs a sign-in says so, rather than showing an old copy.
            Err(e) => match cached {
                Some(mut old) if !matches!(e, OnyxError::Hf(t) if !t.passing()) => {
                    old.stale = true;
                    Ok(old)
                }
                _ => Err(e),
            },
        }
    }

    async fn fetch(&self, repo: &str) -> Result<HfDetails> {
        let info_url = format!("{}/api/models/{repo}", self.base);
        let mut req = self.client.get(&info_url);
        if let Some(t) = hf_token(self.secrets.as_ref()) {
            req = req.bearer_auth(t);
        }
        let answer = req.send().await.map_err(|_| OnyxError::Hf(HfTrouble::Offline))?;
        if let Some(t) = trouble_for_status(answer.status().as_u16()) {
            return Err(OnyxError::Hf(t));
        }
        let body = answer.bytes().await.map_err(|_| OnyxError::Hf(HfTrouble::Offline))?;
        let info = parse_model_info(repo, &body)?;
        // The card is nice to have; a repository without one still shows its facts.
        let card_url = format!("{}/{repo}/raw/main/README.md", self.base);
        let card = match self.get(&card_url).await {
            Ok(r) => r
                .text()
                .await
                .ok()
                .map(|t| strip_front_matter(&t))
                .filter(|t| !t.is_empty()),
            Err(_) => None,
        };
        Ok(HfDetails {
            info: Some(info),
            card,
            fetched_at: now_secs(),
            stale: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const INFO: &str = include_str!("../tests/fixtures/hf-model-info.json");
    const README: &str = include_str!("../tests/fixtures/hf-readme.md");

    #[test]
    fn parses_the_model_facts() {
        let i = parse_model_info("jesdga/Qwen4-35B-A3B-Basalt", INFO.as_bytes()).unwrap();
        assert_eq!(i.downloads, Some(48_213));
        assert_eq!(i.likes, Some(312));
        assert_eq!(i.last_modified.as_deref(), Some("2026-12-10T09:41:07.000Z"));
        assert_eq!(i.license.as_deref(), Some("apache-2.0"));
        assert_eq!(i.parameters, Some(35_100_000_000));
        assert_eq!(i.base_model.as_deref(), Some("Qwen/Qwen4-35B-A3B"));
        assert_eq!(i.task.as_deref(), Some("Image-Text-to-Text"));
        assert!(i.abilities.contains(&Ability::Pictures));
        assert!(i.abilities.contains(&Ability::Reasoning));
        assert!(i.abilities.contains(&Ability::Tools));
        assert!(!i.abilities.contains(&Ability::Video));
    }

    #[test]
    fn parses_a_search_answer_and_drops_private_gated_and_odd_names() {
        let json = br#"[
          {"id":"alice/Tiny-Basalt","downloads":12,"likes":3,"lastModified":"2026-12-01T00:00:00.000Z"},
          {"id":"bob/Locked-Basalt","gated":"manual"},
          {"id":"carol/Hidden","private":true},
          {"id":"a/b/..\\x"},
          {"modelId":"dave/Older-Shape"},
          {"id":"eve/Open","gated":false}
        ]"#;
        let hits = parse_search_results(json).unwrap();
        let repos: Vec<_> = hits.iter().map(|h| h.repo.as_str()).collect();
        assert_eq!(repos, ["alice/Tiny-Basalt", "dave/Older-Shape", "eve/Open"]);
        assert_eq!(hits[0].uploader, "alice");
        assert_eq!(hits[0].downloads, Some(12));
        assert_eq!(hits[0].last_modified.as_deref(), Some("2026-12-01T00:00:00.000Z"));
        assert!(parse_search_results(b"<html>").is_err());
        assert!(parse_search_results(b"[]").unwrap().is_empty());
    }

    #[test]
    fn a_sparse_answer_still_parses() {
        let i = parse_model_info(
            "a/b",
            br#"{"id":"a/b","tags":["license:mit","base_model:quantized:x/y"]}"#,
        )
        .unwrap();
        assert_eq!(i.license.as_deref(), Some("mit"));
        assert_eq!(i.base_model.as_deref(), Some("x/y"));
        assert_eq!(i.downloads, None);
        assert_eq!(i.abilities, vec![Ability::Text]);
        assert!(parse_model_info("a/b", b"<html>").is_err());
    }

    #[test]
    fn task_words_use_hugging_faces_spelling() {
        assert_eq!(task_words("image-text-to-text"), "Image-Text-to-Text");
        assert_eq!(task_words("video-text-to-text"), "Video-Text-to-Text");
        assert_eq!(task_words("text-generation"), "Text Generation");
    }

    #[test]
    fn strips_the_front_matter_from_the_card() {
        let body = strip_front_matter(README);
        assert!(body.starts_with("# Qwen4 35B A3B"));
        assert!(!body.contains("license: apache-2.0"));
        assert_eq!(strip_front_matter("# Just text"), "# Just text");
        assert_eq!(strip_front_matter("---\nonly: yaml\n---\n"), "");
        let long = "x".repeat(MAX_CARD_BYTES + 50);
        assert_eq!(strip_front_matter(&long).len(), MAX_CARD_BYTES);
    }

    async fn server(info_hits: u64) -> MockServer {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/models/jesdga/Qwen4-35B-A3B-Basalt"))
            .respond_with(ResponseTemplate::new(200).set_body_string(INFO))
            .expect(info_hits)
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path("/jesdga/Qwen4-35B-A3B-Basalt/raw/main/README.md"))
            .respond_with(ResponseTemplate::new(200).set_body_string(README))
            .mount(&s)
            .await;
        s
    }

    fn service(dir: &Path, base: &str) -> HfService {
        let mut s = HfService::new(dir.to_path_buf(), Arc::new(MemoryStore::default())).unwrap();
        s.base = base.into();
        s
    }

    #[tokio::test]
    async fn fetches_once_then_uses_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mock = server(1).await;
        let svc = service(dir.path(), &mock.uri());
        let a = svc.details("jesdga/Qwen4-35B-A3B-Basalt").await.unwrap();
        assert!(a.card.as_deref().unwrap().starts_with("# Qwen4"));
        assert!(!a.stale);
        let b = svc.details("jesdga/Qwen4-35B-A3B-Basalt").await.unwrap();
        assert_eq!(a, b);
        // `expect(1)` is checked when the mock server is dropped: a second fetch would fail the test.
    }

    #[tokio::test]
    async fn offline_uses_an_old_copy_or_reports_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let repo = "jesdga/Qwen4-35B-A3B-Basalt";
        // Nothing cached and nothing reachable: an error (the screen shows the catalog text).
        let offline = service(dir.path(), "http://127.0.0.1:9");
        assert!(offline.details(repo).await.is_err());
        // An old copy is returned, marked stale.
        let old = HfDetails {
            info: Some(parse_model_info(repo, INFO.as_bytes()).unwrap()),
            card: Some("# old".into()),
            fetched_at: now_secs() - HF_CACHE_SECS - 10,
            stale: false,
        };
        save_json(&cache_file(dir.path(), repo), &Some(old)).unwrap();
        let got = offline.details(repo).await.unwrap();
        assert!(got.stale);
        assert_eq!(got.card.as_deref(), Some("# old"));
    }

    #[test]
    fn statuses_say_why_the_details_did_not_load() {
        assert_eq!(trouble_for_status(200), None);
        assert_eq!(trouble_for_status(404), Some(HfTrouble::Removed));
        assert_eq!(trouble_for_status(401), Some(HfTrouble::SignIn));
        assert_eq!(trouble_for_status(403), Some(HfTrouble::SignIn));
        assert_eq!(trouble_for_status(429), Some(HfTrouble::Busy));
        assert_eq!(trouble_for_status(503), Some(HfTrouble::Busy));
        assert!(HfTrouble::Busy.passing() && HfTrouble::Offline.passing());
        assert!(!HfTrouble::Removed.passing() && !HfTrouble::SignIn.passing());
    }

    async fn status_server(repo: &str, status: u16) -> MockServer {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/models/{repo}")))
            .respond_with(ResponseTemplate::new(status))
            .mount(&s)
            .await;
        s
    }

    #[tokio::test]
    async fn each_failure_has_its_own_code_and_words() {
        let repo = "jesdga/Qwen4-35B-A3B-Basalt";
        let code = |e: OnyxError| crate::error::ApiError::from(e);
        let dir = tempfile::tempdir().unwrap();
        let offline = service(dir.path(), "http://127.0.0.1:9").details(repo).await.unwrap_err();
        let e = code(offline);
        assert_eq!(e.code, "hf-offline");
        assert_eq!(e.message, "You're offline, so the model card didn't load.");
        for (status, want, words) in [
            (429, "hf-busy", "Hugging Face is busy right now, so the model card didn't load."),
            (502, "hf-busy", "Hugging Face is busy right now, so the model card didn't load."),
            (404, "hf-removed", "This copy was removed or renamed on Hugging Face."),
            (401, "hf-sign-in", "This model needs a Hugging Face sign-in to see its details."),
            (403, "hf-sign-in", "This model needs a Hugging Face sign-in to see its details."),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mock = status_server(repo, status).await;
            let e = code(service(dir.path(), &mock.uri()).details(repo).await.unwrap_err());
            assert_eq!((e.code.as_str(), e.message.as_str()), (want, words), "status {status}");
        }
        // A removed repository says so even when an old copy is saved; a busy Hugging Face shows the old copy.
        let old = HfDetails {
            info: Some(parse_model_info(repo, INFO.as_bytes()).unwrap()),
            card: Some("# old".into()),
            fetched_at: now_secs() - HF_CACHE_SECS - 10,
            stale: false,
        };
        let dir = tempfile::tempdir().unwrap();
        save_json(&cache_file(dir.path(), repo), &Some(old)).unwrap();
        let gone = status_server(repo, 404).await;
        assert!(service(dir.path(), &gone.uri()).details(repo).await.is_err());
        let busy = status_server(repo, 503).await;
        assert!(service(dir.path(), &busy.uri()).details(repo).await.unwrap().stale);
    }

    #[tokio::test]
    async fn refuses_anything_that_is_not_a_repository_name() {
        let dir = tempfile::tempdir().unwrap();
        let svc = service(dir.path(), "http://127.0.0.1:9");
        assert!(svc.details("../../etc/passwd").await.is_err());
        assert!(svc.details("nope").await.is_err());
        assert!(svc.details("a/b/..\\..\\..\\x").await.is_err());
        assert!(svc.details("a/b?x=1").await.is_err());
        assert!(svc.details("a/b/").await.is_err());
    }
}
