//! Cloud model providers. Opt-in: nothing here runs until the user connects a provider with their own key.
//! Keys live only in the operating system's secure store (account `provider:<id>`); what is saved in settings
//! is a [`ProviderConnection`] without the key.

pub mod anthropic;
pub mod compat;
pub mod gemini;
pub mod openai;
pub mod openrouter;

use crate::chat_stream::{ChatOptions, DeltaFn, StreamOutcome, WireMessage};
use crate::error::{OnyxError, Result};
use crate::secrets::{provider_account, SecretStore};
use crate::store::{load_json, save_json};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A model a cloud provider offers. Every cloud model is paid and sends data off this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudModel {
    pub id: String,
    pub name: String,
    pub reads_images: bool,
    /// Always true: shown as "paid, sends data off this PC".
    pub paid: bool,
    /// The connection this model belongs to (`openai`, `compat:ab12cd`, ...).
    pub provider: String,
}

impl CloudModel {
    pub(crate) fn new(id: impl Into<String>, name: impl Into<String>, reads_images: bool) -> Self {
        CloudModel {
            id: id.into(),
            name: name.into(),
            reads_images,
            paid: true,
            provider: String::new(),
        }
    }
}

/// Which kind of provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    Openai,
    Anthropic,
    Gemini,
    Openrouter,
    /// Any server that speaks the OpenAI format at an address the user gives.
    Compat,
}

impl ProviderKind {
    /// The kind's short name (also the connection id, except for `compat`).
    pub fn name(self) -> &'static str {
        match self {
            ProviderKind::Openai => "openai",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Openrouter => "openrouter",
            ProviderKind::Compat => "compat",
        }
    }
}

/// A connected provider, as saved in settings (never holds the key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConnection {
    pub id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub base_url: Option<String>,
    /// True when a key is in the secure store.
    pub connected: bool,
}

/// A cloud (or local-format) model host.
#[async_trait]
pub trait Provider: Send + Sync {
    /// Lists models; also the way a key is checked.
    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>>;
    /// Streams an answer, calling `cb` for every piece.
    async fn stream_chat(
        &self,
        key: &str,
        model: &str,
        messages: &[WireMessage],
        options: &ChatOptions,
        cb: DeltaFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<StreamOutcome>;
    /// Makes one picture from a description (P44). Only providers that offer pictures implement it.
    async fn generate_image(
        &self,
        _key: &str,
        _model: &str,
        _prompt: &str,
    ) -> Result<crate::images::GeneratedImage> {
        Err(OnyxError::Unsupported(
            "This provider doesn't make pictures.".into(),
        ))
    }
    /// The provider's own price for one picture, when it publishes one through its API (OpenRouter). `None`
    /// means "use the checked table in `images.rs`".
    async fn image_price(&self, _key: &str, _model: &str) -> Option<f64> {
        None
    }
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("http client")
}

fn clean_base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// Builds the provider of a kind. `base_url` replaces the official address (needed for `compat`).
pub fn make_provider(kind: ProviderKind, base_url: Option<&str>) -> Result<Box<dyn Provider>> {
    let base = base_url.map(clean_base).filter(|b| !b.is_empty());
    Ok(match kind {
        ProviderKind::Openai => Box::new(openai::OpenAi::new(base)),
        ProviderKind::Anthropic => Box::new(anthropic::Anthropic::new(base)),
        ProviderKind::Gemini => Box::new(gemini::Gemini::new(base)),
        ProviderKind::Openrouter => Box::new(openrouter::OpenRouter::new(base)),
        ProviderKind::Compat => {
            let base = base.ok_or_else(|| {
                OnyxError::Invalid(
                    "Enter the address of the server, for example http://localhost:1234/v1.".into(),
                )
            })?;
            if !(base.starts_with("http://") || base.starts_with("https://")) {
                return Err(OnyxError::Invalid(
                    "The address must start with http:// or https://.".into(),
                ));
            }
            Box::new(compat::Compat::new(base))
        }
    })
}

/// A rough guess whether a model reads pictures, for providers that do not say.
pub fn guess_reads_images(model_id: &str) -> bool {
    let id = model_id.to_lowercase();
    let o_series = id.len() > 1 && id.starts_with('o') && id.as_bytes()[1].is_ascii_digit();
    o_series
        || [
            "gpt-4o",
            "gpt-4.1",
            "gpt-4-turbo",
            "gpt-5",
            "claude",
            "gemini",
            "vision",
            "-vl",
            "llava",
            "pixtral",
            "gemma-3",
            "llama-3.2",
            "llama-4",
            "grok-4",
            "grok-2-vision",
        ]
        .iter()
        .any(|k| id.contains(k))
}

// ---------- connections ----------

#[derive(Debug, Default, Serialize, Deserialize)]
struct ConnectionsFile {
    providers: Vec<ProviderConnection>,
}

/// Connects, lists and disconnects cloud providers; keys go to the secure store.
pub struct ProviderService {
    file: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for ProviderService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderService")
            .field("file", &self.file)
            .finish_non_exhaustive()
    }
}

impl ProviderService {
    /// A service keeping its list in `<app>/config/providers.json`.
    pub fn new(app_dir: &std::path::Path, secrets: Arc<dyn SecretStore>) -> Self {
        ProviderService {
            file: app_dir.join("config").join("providers.json"),
            secrets,
        }
    }

    fn load(&self) -> Result<ConnectionsFile> {
        load_json(&self.file)
    }

    /// All connections, with whether a key is present.
    pub fn list_providers(&self) -> Result<Vec<ProviderConnection>> {
        let mut file = self.load()?;
        for p in &mut file.providers {
            p.connected = self.secrets.get(&provider_account(&p.id)).is_some();
        }
        Ok(file.providers)
    }

    /// Checks the key by listing models, then stores the key and the connection.
    pub async fn connect_provider(
        &self,
        kind: ProviderKind,
        label: &str,
        base_url: Option<&str>,
        key: &str,
    ) -> Result<ProviderConnection> {
        let key = key.trim();
        if key.is_empty() && kind != ProviderKind::Compat {
            return Err(OnyxError::Invalid("Paste your key first.".into()));
        }
        let base = base_url.map(clean_base).filter(|b| !b.is_empty());
        let provider = make_provider(kind, base.as_deref())?;
        provider.list_models(key).await?;
        let mut file = self.load()?;
        let id = if kind == ProviderKind::Compat {
            use rand::RngExt;
            format!("compat:{:06x}", rand::rng().random_range(0..0xff_ffff_u32))
        } else {
            kind.name().to_string()
        };
        self.secrets.set(&provider_account(&id), key)?;
        let default_label = match kind {
            ProviderKind::Openai => "OpenAI",
            ProviderKind::Anthropic => "Anthropic",
            ProviderKind::Gemini => "Google Gemini",
            ProviderKind::Openrouter => "OpenRouter",
            ProviderKind::Compat => "Other server",
        };
        let conn = ProviderConnection {
            id: id.clone(),
            kind,
            label: if label.trim().is_empty() {
                default_label.into()
            } else {
                label.trim().into()
            },
            base_url: base,
            connected: true,
        };
        file.providers.retain(|p| p.id != id);
        file.providers.push(conn.clone());
        save_json(&self.file, &file)?;
        Ok(conn)
    }

    /// Forgets a provider and deletes its key.
    pub fn disconnect_provider(&self, id: &str) -> Result<()> {
        self.secrets.delete(&provider_account(id))?;
        let mut file = self.load()?;
        file.providers.retain(|p| p.id != id);
        save_json(&self.file, &file)
    }

    /// The provider and key of a connection, ready to use.
    pub fn resolve(&self, id: &str) -> Result<(Box<dyn Provider>, String)> {
        let file = self.load()?;
        let conn = file.providers.iter().find(|p| p.id == id).ok_or_else(|| {
            OnyxError::NotFound(
                "That cloud provider isn't connected. Connect it in Settings > Cloud models."
                    .into(),
            )
        })?;
        let key = self
            .secrets
            .get(&provider_account(id))
            .ok_or_else(|| OnyxError::Provider(format!("The key for {} is missing from this computer's secure store. Connect it again in Settings > Cloud models.", conn.label)))?;
        Ok((make_provider(conn.kind, conn.base_url.as_deref())?, key))
    }

    /// Picture models of the connected providers (empty when none can make pictures).
    pub fn list_image_models(&self) -> Result<Vec<crate::images::ImageModel>> {
        Ok(crate::images::image_models(&self.list_providers()?))
    }

    /// The expected cost label ("about $0.04", or "price not confirmed — check your provider") of one picture,
    /// shown before anything is made: the checked table, or the provider's own list (OpenRouter).
    pub async fn estimate_image(&self, id: &str, model: &str) -> Result<String> {
        let conn = self.image_connection(id, model)?;
        if let Some(p) = crate::images::price_for(conn.kind, model) {
            return Ok(crate::images::cost_label(Some(p)));
        }
        let (provider, key) = self.resolve(id)?;
        Ok(crate::images::cost_label(provider.image_price(&key, model).await))
    }

    fn image_connection(&self, id: &str, model: &str) -> Result<ProviderConnection> {
        let conn = self
            .list_providers()?
            .into_iter()
            .find(|p| p.id == id && p.connected)
            .ok_or_else(|| OnyxError::NotFound("That cloud provider isn't connected. Connect it in Settings > Cloud models.".into()))?;
        if !crate::images::models_for_kind(conn.kind).iter().any(|m| m.id == model) {
            return Err(OnyxError::Invalid(format!("{} can't make pictures with that model.", conn.label)));
        }
        Ok(conn)
    }

    /// Makes one picture. Paid, and the description is sent to the provider.
    pub async fn generate_image(&self, id: &str, model: &str, prompt: &str) -> Result<crate::images::GeneratedImage> {
        if prompt.trim().is_empty() {
            return Err(OnyxError::Invalid("Describe the picture first.".into()));
        }
        self.image_connection(id, model)?;
        let (provider, key) = self.resolve(id)?;
        provider.generate_image(&key, model, prompt.trim()).await
    }

    /// The models a connected provider offers (all labelled paid).
    pub async fn list_cloud_models(&self, id: &str) -> Result<Vec<CloudModel>> {
        let (provider, key) = self.resolve(id)?;
        let mut models = provider.list_models(&key).await?;
        for m in &mut models {
            m.provider = id.to_string();
            m.paid = true;
        }
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn connect_validates_then_stores_key_only_in_secure_store() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(header("authorization", "Bearer sk-secret-123"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"data":[{"id":"gpt-4o"},{"id":"text-embedding-3-small"}]}),
            ))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        let svc = ProviderService::new(dir.path(), store.clone());

        // wrong key: nothing stored
        let err = svc
            .connect_provider(ProviderKind::Openai, "", Some(&server.uri()), "sk-wrong")
            .await
            .unwrap_err();
        assert_eq!(err.code(), "provider");
        assert!(store.get("provider:openai").is_none());
        assert!(svc.list_providers().unwrap().is_empty());

        let conn = svc
            .connect_provider(
                ProviderKind::Openai,
                "",
                Some(&server.uri()),
                "sk-secret-123",
            )
            .await
            .unwrap();
        assert_eq!(conn.id, "openai");
        assert_eq!(
            store.get("provider:openai").as_deref(),
            Some("sk-secret-123")
        );

        // the key is in no file, no serialised connection and no Debug output
        let saved = std::fs::read_to_string(dir.path().join("config/providers.json")).unwrap();
        assert!(!saved.contains("sk-secret-123"));
        assert!(!serde_json::to_string(&conn)
            .unwrap()
            .contains("sk-secret-123"));
        assert!(!format!("{conn:?} {svc:?}").contains("sk-secret-123"));
        assert!(svc.list_providers().unwrap()[0].connected);

        let models = svc.list_cloud_models("openai").await.unwrap();
        assert_eq!(models.len(), 1);
        assert!(models[0].paid && models[0].reads_images);
        assert_eq!(models[0].provider, "openai");

        svc.disconnect_provider("openai").unwrap();
        assert!(store.get("provider:openai").is_none());
        assert!(svc.list_providers().unwrap().is_empty());
    }

    #[test]
    fn compat_needs_an_address_and_image_guess_works() {
        assert!(make_provider(ProviderKind::Compat, None).is_err());
        assert!(make_provider(ProviderKind::Compat, Some("ftp://x")).is_err());
        assert!(make_provider(ProviderKind::Compat, Some("http://localhost:1234/v1/")).is_ok());
        assert!(
            guess_reads_images("o3-mini")
                && guess_reads_images("claude-sonnet-5-5")
                && !guess_reads_images("gpt-3.5-turbo")
        );
    }
}
