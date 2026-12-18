//! P8: live numbers from Basalt's `/metrics`.

use crate::error::{OnyxError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MIB: f64 = 1024.0 * 1024.0;

/// What the dashboard shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    /// Speed of the last answer, tokens per second.
    pub tok_s_last: Option<f64>,
    /// Seconds until the last answer started.
    pub ttft_s: Option<f64>,
    /// Share of drafted tokens that were kept (0 to 1).
    pub drafts_accept_rate: Option<f64>,
    pub vram_used_mib: u64,
    pub vram_total_mib: u64,
    pub experts_on_gpu: u64,
    pub experts_total: u64,
    pub experts_spilled: u64,
    pub context_used: u64,
    pub context_capacity: u64,
    /// Basalt's own state word, for example `idle` or `generating`.
    pub state: String,
}

fn f(v: &Value) -> Option<f64> {
    v.as_f64()
}

fn u(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_f64().map(|x| x as u64))
        .unwrap_or(0)
}

/// Reads Basalt's `/metrics` JSON. `vram_total_mib` (from the hardware report) wins over Basalt's own figure.
pub fn parse_metrics(json: &[u8], vram_total_mib: Option<u64>) -> Result<Metrics> {
    let v: Value = serde_json::from_slice(json)?;
    let requests = v["requests"].as_array().cloned().unwrap_or_default();
    let last = requests.first();
    let live = &v["live"];

    let live_speed = f(&live["tok_s"]).filter(|s| *s > 0.0);
    let tok_s_last = live_speed.or_else(|| last.and_then(|r| f(&r["decode_tok_s"])));
    let ttft_s = last.and_then(|r| f(&r["ttft_s"]));

    let (offered, accepted) = requests.iter().fold((0u64, 0u64), |(o, a), r| {
        (o + u(&r["drafts_offered"]), a + u(&r["drafts_accepted"]))
    });
    let drafts_accept_rate = (offered > 0).then(|| accepted as f64 / offered as f64);

    let gpus = v["hardware"]["gpus"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let used: f64 = gpus.iter().map(|g| f(&g["mem_used"]).unwrap_or(0.0)).sum();
    let total: f64 = gpus.iter().map(|g| f(&g["mem_total"]).unwrap_or(0.0)).sum();

    let engine = &v["engine"];
    Ok(Metrics {
        tok_s_last,
        ttft_s,
        drafts_accept_rate,
        vram_used_mib: (used / MIB).round() as u64,
        vram_total_mib: vram_total_mib.unwrap_or((total / MIB).round() as u64),
        experts_on_gpu: u(&engine["expert_slots"]),
        experts_total: u(&engine["expert_total"]),
        experts_spilled: u(&engine["spill"]["experts"]),
        context_used: u(&live["kv"]["used_tokens"]),
        context_capacity: u(&live["kv"]["capacity_tokens"]),
        state: live["state"].as_str().unwrap_or("unknown").to_string(),
    })
}

/// Fetches `/metrics` from the running server.
pub async fn get_metrics(
    base_url: &str,
    api_key: Option<&str>,
    vram_total_mib: Option<u64>,
) -> Result<Metrics> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()?;
    let mut req = client.get(format!("{base_url}/metrics"));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.map_err(|_| {
        OnyxError::Server("The AI isn't running, so there are no numbers to show yet.".into())
    })?;
    let bytes = resp.error_for_status()?.bytes().await?;
    parse_metrics(&bytes, vram_total_mib)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const FIXTURE: &str = include_str!("../../../docs/reference/fixtures/basalt-metrics.json");

    #[test]
    fn maps_the_reference_metrics() {
        let m = parse_metrics(FIXTURE.as_bytes(), Some(16_303)).unwrap();
        assert_eq!(m.tok_s_last, Some(202.7));
        assert_eq!(m.ttft_s, Some(0.13));
        let rate = m.drafts_accept_rate.unwrap();
        assert!((rate - 216.0 / 349.0).abs() < 1e-9);
        assert_eq!(m.vram_used_mib, 15_125);
        assert_eq!(m.vram_total_mib, 16_303);
        assert_eq!(m.experts_on_gpu, 5_343);
        assert_eq!(m.experts_total, 10_240);
        assert_eq!(m.experts_spilled, 4_897);
        assert_eq!(m.context_used, 0);
        assert_eq!(m.context_capacity, 131_072);
        assert_eq!(m.state, "idle");
    }

    #[test]
    fn falls_back_to_basalts_own_vram_total() {
        let m = parse_metrics(FIXTURE.as_bytes(), None).unwrap();
        assert_eq!(m.vram_total_mib, 16_303);
    }

    #[test]
    fn empty_metrics_do_not_fail() {
        let m = parse_metrics(b"{}", None).unwrap();
        assert_eq!(m.tok_s_last, None);
        assert_eq!(m.drafts_accept_rate, None);
        assert_eq!(m.state, "unknown");
        assert!(parse_metrics(b"nope", None).is_err());
    }

    #[tokio::test]
    async fn fetches_from_the_server() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/metrics"))
            .respond_with(ResponseTemplate::new(200).set_body_string(FIXTURE))
            .mount(&server)
            .await;
        let m = get_metrics(&server.uri(), None, Some(16_303))
            .await
            .unwrap();
        assert_eq!(m.experts_total, 10_240);
        assert!(get_metrics("http://127.0.0.1:1", None, None).await.is_err());
    }
}
