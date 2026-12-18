//! Pictures from cloud models (P44). Only cloud providers the person connected with their own key can make
//! pictures; every picture is paid and the description is sent to that provider. Nothing here runs unless the
//! person asks for a picture (the "Make a picture" button, or a tool call they approved on a card).
//!
//! The price table below is an estimate shown **before** anything is made ("about $0.04"). The provider's own
//! bill is the truth.

use crate::chat_stream::check_status;
use crate::error::{OnyxError, Result};
use crate::providers::{ProviderConnection, ProviderKind};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A model that makes pictures, with a rough price for one picture at the size Onyx Studio asks for.
#[derive(Debug, Clone, Copy)]
pub struct ImageModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// US dollars for one picture, `None` when no price is known (the card then says so).
    pub price_usd: Option<f64>,
}

// Prices (US dollars per picture), checked on 2026-12-18 against the providers' own pages:
//  - Google Gemini: https://ai.google.dev/gemini-api/docs/pricing
//      gemini-2.5-flash-image $0.039 (up to 1024x1024), gemini-3.1-flash-image $0.067 (1K),
//      gemini-3-pro-image $0.134 (1K/2K).
//  - OpenRouter: https://openrouter.ai/docs/features/multimodal/image-generation
//      bytedance-seed/seedream-4.5 $0.05 per output image (its own example); the real charge comes back in
//      `usage.cost`.
//  - OpenAI: https://platform.openai.com/docs/pricing#image-generation (could not be re-read on that date;
//      gpt-image-1 medium 1024x1024 is $0.042 and gpt-image-1-mini medium is $0.011 as last published).
// Update this table, not the screens, when a provider changes its prices or models.
const OPENAI: &[ImageModelInfo] = &[
    ImageModelInfo {
        id: "gpt-image-1",
        name: "GPT Image 1",
        price_usd: Some(0.042),
    },
    ImageModelInfo {
        id: "gpt-image-1-mini",
        name: "GPT Image 1 mini",
        price_usd: Some(0.011),
    },
];
const GEMINI: &[ImageModelInfo] = &[
    ImageModelInfo {
        id: "gemini-2.5-flash-image",
        name: "Gemini 2.5 Flash Image",
        price_usd: Some(0.039),
    },
    ImageModelInfo {
        id: "gemini-3.1-flash-image",
        name: "Gemini 3.1 Flash Image",
        price_usd: Some(0.067),
    },
    ImageModelInfo {
        id: "gemini-3-pro-image",
        name: "Gemini 3 Pro Image",
        price_usd: Some(0.134),
    },
];
const OPENROUTER: &[ImageModelInfo] = &[
    ImageModelInfo {
        id: "bytedance-seed/seedream-4.5",
        name: "Seedream 4.5",
        price_usd: Some(0.05),
    },
    ImageModelInfo {
        id: "google/gemini-2.5-flash-image",
        name: "Gemini 2.5 Flash Image",
        price_usd: Some(0.039),
    },
];

/// The picture models a kind of provider offers (empty when it offers none: Anthropic and other servers).
pub fn models_for_kind(kind: ProviderKind) -> &'static [ImageModelInfo] {
    match kind {
        ProviderKind::Openai => OPENAI,
        ProviderKind::Gemini => GEMINI,
        ProviderKind::Openrouter => OPENROUTER,
        ProviderKind::Anthropic | ProviderKind::Compat => &[],
    }
}

/// The kind of a built-in connection from its id (`openai`, `gemini`, `openrouter`).
pub fn kind_from_id(id: &str) -> Option<ProviderKind> {
    match id {
        "openai" => Some(ProviderKind::Openai),
        "gemini" => Some(ProviderKind::Gemini),
        "openrouter" => Some(ProviderKind::Openrouter),
        _ => None,
    }
}

/// What one picture of this model is expected to cost, from the table.
pub fn price_for(kind: ProviderKind, model: &str) -> Option<f64> {
    models_for_kind(kind)
        .iter()
        .find(|m| m.id == model)
        .and_then(|m| m.price_usd)
}

/// "about $0.04", or a plain sentence when the price isn't known.
pub fn cost_label(price: Option<f64>) -> String {
    match price {
        Some(p) => format!("about ${p:.2}"),
        None => "price not known; check the provider's price list".to_string(),
    }
}

/// A picture model offered by a connected provider, as the screens see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageModel {
    /// The connection (`openai`, `gemini`, `openrouter`).
    pub provider: String,
    pub provider_label: String,
    pub model: String,
    pub name: String,
    /// "about $0.04".
    pub cost: String,
    /// Always true: shown as "paid, sends your description to <provider>".
    pub paid: bool,
}

/// The picture models of the connections that have a key (the caller passes only connected ones).
pub fn image_models(connections: &[ProviderConnection]) -> Vec<ImageModel> {
    connections
        .iter()
        .filter(|c| c.connected)
        .flat_map(|c| {
            models_for_kind(c.kind).iter().map(move |m| ImageModel {
                provider: c.id.clone(),
                provider_label: c.label.clone(),
                model: m.id.to_string(),
                name: m.name.to_string(),
                cost: cost_label(m.price_usd),
                paid: true,
            })
        })
        .collect()
}

/// A finished picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedImage {
    pub bytes: Vec<u8>,
    pub mime: String,
}

/// The biggest picture accepted from a provider.
const MAX_IMAGE_BYTES: usize = 30 * 1024 * 1024;

fn decode(b64: &str, mime: &str) -> Result<GeneratedImage> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| OnyxError::Provider("The picture that came back was damaged.".into()))?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err(OnyxError::Provider(
            "The picture that came back was empty or too big.".into(),
        ));
    }
    let mime = if mime.starts_with("image/") {
        mime
    } else {
        sniff(&bytes)
    };
    Ok(GeneratedImage {
        bytes,
        mime: mime.to_string(),
    })
}

fn sniff(b: &[u8]) -> &'static str {
    if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"RIFF") {
        "image/webp"
    } else {
        "image/png"
    }
}

fn no_picture(who: &str) -> OnyxError {
    OnyxError::Provider(format!(
        "{who} didn't return a picture. It may have refused the description; try different words."
    ))
}

async fn post(
    client: &reqwest::Client,
    who: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &Value,
) -> Result<Value> {
    let mut req = client
        .post(url)
        .timeout(std::time::Duration::from_secs(150))
        .json(body);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| OnyxError::Provider(format!("Couldn't reach {who}: {e}")))?;
    let resp = check_status(who, resp).await?;
    resp.json::<Value>().await.map_err(|_| {
        OnyxError::Provider(format!("{who} sent an answer Onyx Studio couldn't read."))
    })
}

/// OpenAI: `POST {base}/images/generations`; the picture comes back inline (`data[0].b64_json`).
pub async fn openai(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    model: &str,
    prompt: &str,
) -> Result<GeneratedImage> {
    let bearer = format!("Bearer {key}");
    let v = post(
        client,
        "OpenAI",
        &format!("{base}/images/generations"),
        &[("authorization", &bearer)],
        &json!({"model": model, "prompt": prompt, "n": 1, "size": "1024x1024"}),
    )
    .await?;
    let b64 = v["data"][0]["b64_json"]
        .as_str()
        .ok_or_else(|| no_picture("OpenAI"))?;
    decode(b64, "")
}

/// Gemini: `generateContent` asking for a picture; it comes back as `inlineData` in a part.
pub async fn gemini(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    model: &str,
    prompt: &str,
) -> Result<GeneratedImage> {
    let v = post(
        client,
        "Google Gemini",
        &format!("{base}/models/{model}:generateContent"),
        &[("x-goog-api-key", key)],
        &json!({
            "contents": [{"role": "user", "parts": [{"text": prompt}]}],
            "generationConfig": {"responseModalities": ["TEXT", "IMAGE"]}
        }),
    )
    .await?;
    let parts = v["candidates"][0]["content"]["parts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for p in parts {
        let d = if p["inlineData"].is_object() {
            &p["inlineData"]
        } else {
            &p["inline_data"]
        };
        if let Some(data) = d["data"].as_str() {
            let mime = d["mimeType"]
                .as_str()
                .or_else(|| d["mime_type"].as_str())
                .unwrap_or("");
            return decode(data, mime);
        }
    }
    Err(no_picture("Google Gemini"))
}

/// OpenRouter: `POST {base}/images`; only inline pictures are used (a download link would be a new host).
pub async fn openrouter(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    model: &str,
    prompt: &str,
) -> Result<GeneratedImage> {
    let bearer = format!("Bearer {key}");
    let v = post(
        client,
        "OpenRouter",
        &format!("{base}/images"),
        &[("authorization", &bearer)],
        &json!({"model": model, "prompt": prompt, "n": 1, "response_format": "b64_json"}),
    )
    .await?;
    let item = &v["data"][0];
    let b64 = item["b64_json"]
        .as_str()
        .ok_or_else(|| no_picture("OpenRouter"))?;
    decode(b64, item["media_type"].as_str().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfakepicture";

    fn b64() -> String {
        base64::engine::general_purpose::STANDARD.encode(PNG)
    }

    fn conn(id: &str, kind: ProviderKind, connected: bool) -> ProviderConnection {
        ProviderConnection {
            id: id.into(),
            kind,
            label: id.into(),
            base_url: None,
            connected,
        }
    }

    #[test]
    fn only_connected_providers_that_make_pictures_are_offered() {
        let all = [
            conn("openai", ProviderKind::Openai, true),
            conn("anthropic", ProviderKind::Anthropic, true),
            conn("gemini", ProviderKind::Gemini, false),
            conn("compat:1", ProviderKind::Compat, true),
        ];
        let m = image_models(&all);
        assert!(!m.is_empty() && m.iter().all(|x| x.provider == "openai" && x.paid));
        assert!(
            image_models(&all[1..]).is_empty(),
            "no picture provider connected: nothing offered"
        );
    }

    #[test]
    fn costs_read_in_plain_words() {
        assert_eq!(
            cost_label(price_for(ProviderKind::Gemini, "gemini-2.5-flash-image")),
            "about $0.04"
        );
        assert_eq!(cost_label(Some(0.011)), "about $0.01");
        assert!(cost_label(price_for(ProviderKind::Openai, "nope")).contains("not known"));
    }

    #[tokio::test]
    async fn openai_picture_is_read_from_the_answer() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/images/generations"))
            .and(header("authorization", "Bearer k"))
            .and(body_partial_json(
                json!({"model": "gpt-image-1", "prompt": "a fox"}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"data": [{"b64_json": b64()}]})),
            )
            .mount(&server)
            .await;
        let img = openai(
            &reqwest::Client::new(),
            &server.uri(),
            "k",
            "gpt-image-1",
            "a fox",
        )
        .await
        .unwrap();
        assert_eq!(img.bytes, PNG);
        assert_eq!(img.mime, "image/png");
    }

    #[tokio::test]
    async fn gemini_picture_is_read_from_inline_data() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/models/gemini-2.5-flash-image:generateContent"))
            .and(header("x-goog-api-key", "k"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"candidates": [{"content": {"parts": [
                {"text": "Here you go"}, {"inlineData": {"mimeType": "image/jpeg", "data": b64()}}]}}]})))
            .mount(&server)
            .await;
        let img = gemini(
            &reqwest::Client::new(),
            &server.uri(),
            "k",
            "gemini-2.5-flash-image",
            "a fox",
        )
        .await
        .unwrap();
        assert_eq!(img.mime, "image/jpeg");
        // A refusal with only text is a plain error, not a broken file.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!({"candidates": [{"content": {"parts": [{"text": "No"}]}}]}),
                ),
            )
            .mount(&server)
            .await;
        let e = gemini(&reqwest::Client::new(), &server.uri(), "k", "m", "x")
            .await
            .unwrap_err();
        assert!(e.to_string().contains("didn't return a picture"));
    }

    #[tokio::test]
    async fn openrouter_uses_only_inline_pictures() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/images"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!({"data": [{"b64_json": b64(), "media_type": "image/png"}]}),
                ),
            )
            .mount(&server)
            .await;
        assert!(
            openrouter(&reqwest::Client::new(), &server.uri(), "k", "m", "x")
                .await
                .is_ok()
        );
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"data": [{"url": "https://elsewhere.example/a.png"}]})),
            )
            .mount(&server)
            .await;
        assert!(
            openrouter(&reqwest::Client::new(), &server.uri(), "k", "m", "x")
                .await
                .is_err()
        );
    }
}
