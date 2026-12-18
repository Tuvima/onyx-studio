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

/// A model that makes pictures, with the size and quality Onyx Studio asks it for.
#[derive(Debug, Clone, Copy)]
pub struct ImageModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// The quality Onyx Studio asks for (`""` when the provider has no such setting).
    pub quality: &'static str,
    /// The size Onyx Studio asks for (`1024x1024`, or the provider's `1K`).
    pub size: &'static str,
}

/// One confirmed price: US dollars for one picture of `model` at `quality` and `size`.
#[derive(Debug, Clone, Copy)]
struct Price {
    model: &'static str,
    quality: &'static str,
    size: &'static str,
    usd: f64,
}

// Models and prices, checked on 2026-12-18 against each provider's own pages. Only prices a provider publishes
// per picture are listed; anything else shows "price not confirmed — check your provider" instead of a number.
// Update this table, not the screens, when a provider changes its prices or models.
//
//  - OpenAI: https://developers.openai.com/api/docs/pricing ,
//    https://developers.openai.com/api/docs/models/gpt-image-2.6-sunburst(.md) ,
//    https://developers.openai.com/api/docs/models/gpt-image-2.6-flare ,
//    https://developers.openai.com/api/docs/guides/image-generation .
//    The current picture models are gpt-image-2.6-sunburst and gpt-image-2.6-flare. They are billed per token
//    ($30 per million image output tokens) and OpenAI publishes no per-picture price for them: not confirmed.
//    Shut down, so not offered: gpt-image-1 (2026-10-23; it was $0.011 low / $0.042 medium at 1024x1024 and
//    $0.016 low at 1024x1536 or 1536x1024, https://developers.openai.com/api/docs/models/gpt-image-1),
//    gpt-image-1.5 and gpt-image-1-mini (both 2026-12-01, same address with their ids).
//  - Google Gemini: https://ai.google.dev/gemini-api/docs/pricing (standard tier, per output picture)
//    gemini-2.5-flash-image $0.039 (up to 1024x1024), gemini-3.1-flash-image $0.067 (1K),
//    gemini-3-pro-image $0.134 (1K/2K). The 1K prices assume Gemini's default 1K size (Onyx asks for no other).
//  - OpenRouter: https://openrouter.ai/docs/features/multimodal/image-generation . No price is written here:
//    it is read from OpenRouter's own list for the model (`GET /images/models/{id}/endpoints`, the
//    `output_image` line per `image`) when a picture is about to be made; without one it is "not confirmed".
const OPENAI: &[ImageModelInfo] = &[
    ImageModelInfo { id: "gpt-image-2.6-flare", name: "GPT Image 2.6 Flare (fast)", quality: "medium", size: "1024x1024" },
    ImageModelInfo { id: "gpt-image-2.6-sunburst", name: "GPT Image 2.6 Sunburst (detailed)", quality: "medium", size: "1024x1024" },
];
const GEMINI: &[ImageModelInfo] = &[
    ImageModelInfo { id: "gemini-2.5-flash-image", name: "Gemini 2.5 Flash Image", quality: "", size: "1024x1024" },
    ImageModelInfo { id: "gemini-3.1-flash-image", name: "Gemini 3.1 Flash Image", quality: "", size: "1K" },
    ImageModelInfo { id: "gemini-3-pro-image", name: "Gemini 3 Pro Image", quality: "", size: "1K" },
];
const OPENROUTER: &[ImageModelInfo] = &[
    ImageModelInfo { id: "bytedance-seed/seedream-4.5", name: "Seedream 4.5", quality: "", size: "" },
    ImageModelInfo { id: "google/gemini-2.5-flash-image", name: "Gemini 2.5 Flash Image", quality: "", size: "" },
];
const PRICES: &[Price] = &[
    Price { model: "gemini-2.5-flash-image", quality: "", size: "1024x1024", usd: 0.039 },
    Price { model: "gemini-3.1-flash-image", quality: "", size: "1K", usd: 0.067 },
    Price { model: "gemini-3-pro-image", quality: "", size: "1K", usd: 0.134 },
];

/// What is shown when no price is confirmed.
pub const PRICE_NOT_CONFIRMED: &str = "price not confirmed \u{2014} check your provider";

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

/// The model as Onyx Studio asks for it (quality and size), when this kind of provider offers it.
pub fn model_info(kind: ProviderKind, model: &str) -> Option<&'static ImageModelInfo> {
    models_for_kind(kind).iter().find(|m| m.id == model)
}

/// What one picture of this model is expected to cost at the quality and size Onyx Studio asks for, from the
/// confirmed prices only (`None`: not confirmed).
pub fn price_for(kind: ProviderKind, model: &str) -> Option<f64> {
    let m = model_info(kind, model)?;
    PRICES
        .iter()
        .find(|p| p.model == m.id && p.quality == m.quality && p.size == m.size)
        .map(|p| p.usd)
}

/// "about $0.04", or "price not confirmed — check your provider".
pub fn cost_label(price: Option<f64>) -> String {
    match price {
        Some(p) if p.is_finite() && p > 0.0 => {
            // Small prices keep a third digit ("about $0.011"), so a cheap picture isn't shown as free.
            if p < 0.1 && (p * 100.0).fract().abs() > 1e-9 {
                format!("about ${p:.3}")
            } else {
                format!("about ${p:.2}")
            }
        }
        _ => PRICE_NOT_CONFIRMED.to_string(),
    }
}

/// OpenRouter's own price for one picture of `model` (`GET {base}/images/models/{model}/endpoints`): the
/// highest `output_image` price per `image` among its endpoints without a size variant, so the estimate is never
/// below the real charge. `None` when OpenRouter gives none (the card then says "not confirmed").
pub async fn openrouter_price(client: &reqwest::Client, base: &str, key: &str, model: &str) -> Option<f64> {
    // The id goes into the address: only the plain `author/name` shape is allowed.
    let ok = model.split('/').count() == 2
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
        && !model.contains("..");
    if !ok {
        return None;
    }
    let resp = client
        .get(format!("{base}/images/models/{model}/endpoints"))
        .bearer_auth(key)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    openrouter_price_from(&v)
}

fn openrouter_price_from(v: &Value) -> Option<f64> {
    let endpoints = v["endpoints"].as_array().or_else(|| v["data"]["endpoints"].as_array())?;
    endpoints
        .iter()
        .flat_map(|e| e["pricing"].as_array().cloned().unwrap_or_default())
        .filter(|p| p["billable"] == "output_image" && p["unit"] == "image" && p["variant"].is_null())
        .filter_map(|p| match &p["cost_usd"] {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        })
        .filter(|c| c.is_finite() && *c > 0.0)
        .reduce(f64::max)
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
                cost: cost_label(price_for(c.kind, m.id)),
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
/// The widest or tallest picture accepted (pixels), and the most pixels in all.
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 40_000_000;

/// Reads a picture a provider sent. Only PNG, JPEG and WebP are kept, recognised from the bytes themselves (the
/// provider's own type is ignored: a model that can answer with SVG or GIF never gets one into a chat), within the
/// size limits above.
fn decode(b64: &str, _provider_mime: &str) -> Result<GeneratedImage> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| OnyxError::Provider("The picture that came back was damaged.".into()))?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err(OnyxError::Provider(
            "The picture that came back was empty or too big.".into(),
        ));
    }
    let mime = checked_picture(&bytes)?;
    Ok(GeneratedImage {
        bytes,
        mime: mime.to_string(),
    })
}

/// The type of a PNG, JPEG or WebP picture whose size is within the limits; an error for anything else.
pub fn checked_picture(b: &[u8]) -> Result<&'static str> {
    let unreadable =
        || OnyxError::Provider("The picture that came back isn't a PNG, JPEG or WebP picture, so it wasn't kept.".into());
    let (mime, size) = if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", png_size(b))
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("image/jpeg", jpeg_size(b))
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        ("image/webp", webp_size(b))
    } else {
        return Err(unreadable());
    };
    let (w, h) = size.ok_or_else(unreadable)?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(OnyxError::Provider("The picture that came back was too big, so it wasn't kept.".into()));
    }
    Ok(mime)
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    // The first chunk must be IHDR: width and height follow its name.
    (b.get(12..16)? == b"IHDR").then_some(())?;
    Some((be32(b, 16)?, be32(b, 20)?))
}

fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        // Start-of-frame markers (not DHT C4, JPG C8 or DAC CC) carry the size.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]);
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]);
            return Some((u32::from(w), u32::from(h)));
        }
        if len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

fn webp_size(b: &[u8]) -> Option<(u32, u32)> {
    let le24 = |i: usize| -> Option<u32> {
        let s = b.get(i..i + 3)?;
        Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
    };
    match b.get(12..16)? {
        b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
        b"VP8L" => {
            (*b.get(20)? == 0x2F).then_some(())?;
            let s = b.get(21..25)?;
            let bits = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " => {
            (b.get(23..26)? == [0x9D, 0x01, 0x2A]).then_some(())?;
            let w = u16::from_le_bytes([*b.get(26)?, *b.get(27)?]) & 0x3FFF;
            let h = u16::from_le_bytes([*b.get(28)?, *b.get(29)?]) & 0x3FFF;
            Some((u32::from(w), u32::from(h)))
        }
        _ => None,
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

/// What is asked of OpenAI: one PNG at the quality and size the price table assumes (never "auto", which may
/// pick a dearer quality than the card showed).
fn openai_body(model: &str, prompt: &str) -> Value {
    let info = model_info(ProviderKind::Openai, model);
    json!({
        "model": model,
        "prompt": prompt,
        "n": 1,
        "size": info.map_or("1024x1024", |m| m.size),
        "quality": info.map_or("medium", |m| m.quality),
        "output_format": "png",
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
        &openai_body(model, prompt),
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

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x04\x00\x00\x00\x04\x00\x08\x06\x00\x00\x00fakepicture";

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
            "about $0.039"
        );
        assert_eq!(cost_label(price_for(ProviderKind::Gemini, "gemini-3-pro-image")), "about $0.13");
        assert_eq!(cost_label(Some(0.011)), "about $0.011");
        assert_eq!(cost_label(Some(0.05)), "about $0.05");
        assert_eq!(cost_label(price_for(ProviderKind::Openai, "nope")), PRICE_NOT_CONFIRMED);
        assert_eq!(cost_label(Some(0.0)), PRICE_NOT_CONFIRMED);
        assert_eq!(cost_label(Some(f64::NAN)), PRICE_NOT_CONFIRMED);
    }

    /// Only prices the providers publish per picture are shown as numbers (checked 2026-12-18): OpenAI's current
    /// models and OpenRouter's (read live) are "not confirmed"; the shut-down gpt-image-1 isn't offered at all.
    #[test]
    fn only_confirmed_prices_are_numbers() {
        for m in OPENAI {
            assert_eq!(cost_label(price_for(ProviderKind::Openai, m.id)), PRICE_NOT_CONFIRMED, "{}", m.id);
            assert!(!m.quality.is_empty() && m.quality != "auto", "a fixed quality is always asked for");
        }
        for m in OPENROUTER {
            assert!(price_for(ProviderKind::Openrouter, m.id).is_none());
        }
        for m in GEMINI {
            assert!(price_for(ProviderKind::Gemini, m.id).is_some(), "{}", m.id);
        }
        for gone in ["gpt-image-1", "gpt-image-1.5", "gpt-image-1-mini"] {
            assert!(model_info(ProviderKind::Openai, gone).is_none(), "{gone} is shut down");
        }
        // Every price row belongs to a model offered at exactly that quality and size.
        for p in PRICES {
            let all = OPENAI.iter().chain(GEMINI).chain(OPENROUTER);
            assert!(all.clone().any(|m| m.id == p.model && m.quality == p.quality && m.size == p.size), "{}", p.model);
        }
    }

    #[test]
    fn openrouter_price_comes_from_its_own_list() {
        let v = json!({"id": "bytedance-seed/seedream-4.5", "endpoints": [
            {"pricing": [{"billable": "input_image", "unit": "image", "cost_usd": 0.9},
                         {"billable": "output_image", "unit": "image", "cost_usd": 0.05},
                         {"billable": "output_image", "unit": "image", "variant": "4k", "cost_usd": 0.2}]},
            {"pricing": [{"billable": "output_image", "unit": "image", "cost_usd": "0.06"}]}]});
        assert_eq!(openrouter_price_from(&v), Some(0.06), "the highest plain picture price");
        let per_mp = json!({"endpoints": [{"pricing": [{"billable": "output_image", "unit": "megapixel", "cost_usd": 0.01}]}]});
        assert_eq!(openrouter_price_from(&per_mp), None);
        assert_eq!(openrouter_price_from(&json!({})), None);
    }

    #[tokio::test]
    async fn openrouter_price_is_read_live_and_odd_ids_are_never_sent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/images/models/bytedance-seed/seedream-4.5/endpoints"))
            .and(header("authorization", "Bearer k"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"endpoints": [{"pricing": [
                {"billable": "output_image", "unit": "image", "cost_usd": 0.05}]}]})))
            .mount(&server)
            .await;
        let c = reqwest::Client::new();
        assert_eq!(openrouter_price(&c, &server.uri(), "k", "bytedance-seed/seedream-4.5").await, Some(0.05));
        for bad in ["../../x/y", "a/b/c", "a?b/c", "nope"] {
            assert_eq!(openrouter_price(&c, &server.uri(), "k", bad).await, None, "{bad}");
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[test]
    fn only_png_jpeg_and_webp_pictures_within_limits_are_kept() {
        assert_eq!(checked_picture(PNG).unwrap(), "image/png");
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0, 0, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x02, 0x00, 0x03, 0x00, 0x03];
        assert_eq!(checked_picture(&jpeg).unwrap(), "image/jpeg");
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend_from_slice(&[0xFF, 0x03, 0x00, 0xFF, 0x03, 0x00]);
        assert_eq!(checked_picture(&webp).unwrap(), "image/webp");
        for bad in [
            &b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>"[..],
            b"GIF89a\x01\0\x01\0",
            b"RIFF\0\0\0\0WAVEfmt ",
            b"\x89PNG\r\n\x1a\n",
            b"",
        ] {
            assert!(checked_picture(bad).is_err());
        }
        // Too wide (9000 px) or too many pixels.
        let mut huge = PNG.to_vec();
        huge[16..20].copy_from_slice(&9000u32.to_be_bytes());
        assert!(checked_picture(&huge).is_err());
        let mut zero = PNG.to_vec();
        zero[20..24].copy_from_slice(&0u32.to_be_bytes());
        assert!(checked_picture(&zero).is_err());
        // The provider's own type is ignored: an SVG labelled image/png is still refused.
        let svg = base64::engine::general_purpose::STANDARD.encode("<svg/>");
        assert!(decode(&svg, "image/png").is_err());
    }

    #[tokio::test]
    async fn openai_picture_is_read_from_the_answer() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/images/generations"))
            .and(header("authorization", "Bearer k"))
            .and(body_partial_json(
                json!({"model": "gpt-image-2.6-flare", "prompt": "a fox", "quality": "medium", "size": "1024x1024", "output_format": "png"}),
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
            "gpt-image-2.6-flare",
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
        assert_eq!(img.mime, "image/png", "the type comes from the bytes, not the provider's label");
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
