//! Streaming chat plumbing shared by the local engine and every cloud provider: the neutral
//! request format, a server-sent-events parser, 50 ms batching of text for the screen, and plain-English
//! errors for failed requests.

use crate::error::{ApiError, OnyxError, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How often text may be sent to the screen (never one update per token).
pub const BATCH_WINDOW: Duration = Duration::from_millis(50);

/// Speed figures of one answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub tokens: u64,
    pub tok_s: f64,
    pub ttft_s: f64,
}

/// What the screen receives while an answer is written (`onyx://chat`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatEvent {
    pub chat_id: String,
    pub message_id: String,
    pub delta: String,
    pub reasoning_delta: String,
    pub done: bool,
    pub stats: Option<Stats>,
    pub error: Option<ApiError>,
    /// A tool the AI wants to use, or what became of it (P33). Carried on the same event channel so a
    /// paired phone sees the same approval card as this PC.
    #[serde(default)]
    pub tool: Option<crate::tools::ToolEvent>,
    /// Which answer of a comparison this piece belongs to: 0 is the chat's own model, 1 the one chosen with
    /// "Compare with…" (P36). `None` for an ordinary reply.
    #[serde(default)]
    pub side: Option<u8>,
}

/// Per-message options from the chat box.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatOptions {
    /// `low`, `medium`, `high` (Basalt also takes its own tiers); `None` lets the model decide.
    pub reasoning_effort: Option<String>,
    pub temperature: Option<f32>,
    /// The person turned "Tools" on for this chat (chat box > Tools). Tools still need to be on in Settings.
    #[serde(default)]
    pub use_tools: bool,
    /// The tools offered to the model for this request. Filled in by the chat service from this PC's own
    /// settings, never read from a screen or another device.
    #[serde(skip)]
    pub tools: Vec<ToolSpec>,
    /// Paid tools (pictures) are not offered or run: set by the host for a paired device the owner did not allow
    /// to use this PC's cloud models. Never read from a screen or another device.
    #[serde(skip)]
    pub no_paid_tools: bool,
    /// The exact answer format from Settings > Advanced (P36). Filled in by the chat service from this PC's own
    /// settings, never read from a screen or another device.
    #[serde(skip)]
    pub response_format: Option<ResponseFormat>,
}

/// An exact shape the answer must have.
#[derive(Debug, Clone, PartialEq)]
pub enum ResponseFormat {
    /// Any valid JSON.
    Json,
    /// JSON that matches this JSON Schema.
    Schema(serde_json::Value),
}

impl ResponseFormat {
    /// The OpenAI-format `response_format` field (also what Basalt and compatible servers take).
    pub fn openai_value(&self) -> serde_json::Value {
        match self {
            ResponseFormat::Json => serde_json::json!({"type": "json_object"}),
            ResponseFormat::Schema(s) => serde_json::json!({
                "type": "json_schema",
                "json_schema": {"name": "answer", "schema": s}
            }),
        }
    }
}

/// A tool described to the model (name, plain description and the shape of its arguments).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: serde_json::Value,
}

/// A tool call the model asked for. `arguments` is the JSON text exactly as the model wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    /// Gemini's `thoughtSignature` for this call, to be sent back with it on the next request (other providers
    /// leave it empty). Missing in chats saved before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WireRole {
    System,
    User,
    Assistant,
    /// Results of tool calls.
    Tool,
}

/// One piece of a message, ready to send (files already read and base64-encoded).
#[derive(Debug, Clone, PartialEq)]
pub enum WirePart {
    Text(String),
    Image {
        name: String,
        mime: String,
        data: String,
    },
    Document {
        name: String,
        mime: String,
        data: String,
    },
    /// A tool call the assistant made.
    ToolCall(ToolCall),
    /// What a tool call returned (or why it did not run).
    ToolResult {
        call_id: String,
        name: String,
        content: String,
    },
}

/// Writes past tool calls and results as plain text. Some providers (Anthropic, Gemini) reject tool blocks in a
/// request that offers no tools, which happens when the person turns tools off in a chat that already used them.
pub fn tool_history_as_text(messages: &[WireMessage]) -> Vec<WireMessage> {
    messages
        .iter()
        .map(|m| {
            let parts: Vec<WirePart> = m
                .parts
                .iter()
                .map(|p| match p {
                    WirePart::ToolCall(c) => {
                        WirePart::Text(format!("[Used tool {}: {}]", c.name, c.arguments))
                    }
                    WirePart::ToolResult { name, content, .. } => {
                        WirePart::Text(format!("[Result of {name}: {content}]"))
                    }
                    other => other.clone(),
                })
                .collect();
            WireMessage { role: m.role, parts }
        })
        .collect()
}

/// True when any message holds a tool call or result.
pub fn has_tool_history(messages: &[WireMessage]) -> bool {
    messages
        .iter()
        .flat_map(|m| m.parts.iter())
        .any(|p| matches!(p, WirePart::ToolCall(_) | WirePart::ToolResult { .. }))
}

/// A message in the neutral format every provider converts from.
#[derive(Debug, Clone, PartialEq)]
pub struct WireMessage {
    pub role: WireRole,
    pub parts: Vec<WirePart>,
}

impl WireMessage {
    /// A text-only message.
    pub fn text(role: WireRole, text: impl Into<String>) -> Self {
        WireMessage {
            role,
            parts: vec![WirePart::Text(text.into())],
        }
    }
}

/// Replaces pictures with a short note, for models that cannot read images.
pub fn degrade_images(messages: &mut [WireMessage]) {
    for m in messages {
        for p in &mut m.parts {
            if let WirePart::Image { name, .. } = p {
                *p = WirePart::Text(format!("[picture: {name}, not shown to this model]"));
            }
        }
    }
}

/// A piece of a streamed answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delta {
    pub text: String,
    pub reasoning: String,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.reasoning.is_empty()
    }
}

/// What a finished stream reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamOutcome {
    /// Tokens written, when the provider says.
    pub tokens: Option<u64>,
    /// Tools the model asked to use, in order (empty for an ordinary answer).
    pub tool_calls: Vec<ToolCall>,
}

/// Callback receiving each parsed piece.
pub type DeltaFn<'a> = &'a (dyn Fn(Delta) + Send + Sync);

/// Collects small deltas and releases them at most once per 50 ms window.
/// The first delta goes out at once so the first words appear quickly.
pub struct Batcher {
    window: Duration,
    last: Option<Instant>,
    pending: Delta,
}

impl Default for Batcher {
    fn default() -> Self {
        Batcher {
            window: BATCH_WINDOW,
            last: None,
            pending: Delta::default(),
        }
    }
}

impl Batcher {
    /// Adds a delta. Returns what to send now, if the window allows.
    pub fn push(&mut self, d: Delta) -> Option<Delta> {
        self.pending.text.push_str(&d.text);
        self.pending.reasoning.push_str(&d.reasoning);
        let now = Instant::now();
        let due = self
            .last
            .is_none_or(|l| now.duration_since(l) >= self.window);
        if due && !self.pending.is_empty() {
            self.last = Some(now);
            return Some(std::mem::take(&mut self.pending));
        }
        None
    }

    /// Everything still held back (at the end of an answer).
    pub fn flush(&mut self) -> Option<Delta> {
        (!self.pending.is_empty()).then(|| std::mem::take(&mut self.pending))
    }
}

/// One server-sent event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Incremental parser for `text/event-stream`. Chunks may end anywhere, even mid-line or mid-character.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes; returns every event completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.line(&line, &mut out);
        }
        out
    }

    /// Ends the stream; an event without a closing blank line is still delivered.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).into_owned();
            let line = line.trim_end_matches('\r').to_string();
            self.line(&line, &mut out);
        }
        self.line("", &mut out);
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: self.data.join("\n"),
                });
                self.data.clear();
            }
            self.event = None;
        } else if line.starts_with(':') {
            // comment / keep-alive
        } else {
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "data" => self.data.push(value.to_string()),
                "event" => self.event = Some(value.to_string()),
                _ => {}
            }
        }
    }
}

/// Reads a streaming response, handing each event to `on_event` until it returns `Ok(false)`, the stream ends,
/// or `cancel` fires (`Err(Cancelled)`).
pub async fn drive_sse(
    resp: reqwest::Response,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(SseEvent) -> Result<bool>,
) -> Result<()> {
    let mut parser = SseParser::new();
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(OnyxError::Cancelled),
            n = stream.next() => n,
        };
        match next {
            Some(Ok(bytes)) => {
                for ev in parser.push(&bytes) {
                    if !on_event(ev)? {
                        return Ok(());
                    }
                }
            }
            Some(Err(e)) => return Err(e.into()),
            None => {
                for ev in parser.finish() {
                    if !on_event(ev)? {
                        return Ok(());
                    }
                }
                return Ok(());
            }
        }
    }
}

/// A plain-English error for a failed request (never includes keys).
pub fn http_error(who: &str, status: u16, body: &str) -> OnyxError {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["message"].as_str())
                .map(String::from)
        })
        .unwrap_or_default();
    // Messages about a refused key can echo part of it, so they are never passed on.
    let detail: String = if matches!(status, 401 | 403) {
        String::new()
    } else {
        detail.chars().take(300).collect()
    };
    let msg = match status {
        401 | 403 => {
            format!("{who} didn't accept the key. It may be wrong, expired or missing permission.")
        }
        404 => format!("{who} doesn't have that model (or that address)."),
        429 => format!("{who} says you've sent too many requests or used up your credit."),
        503 => format!("{who} is busy or switched off right now."),
        _ => format!("{who} returned an error ({status})."),
    };
    OnyxError::Provider(if detail.is_empty() {
        msg
    } else {
        format!("{msg} It said: {detail}")
    })
}

/// Passes a successful response through; turns anything else into a plain-English error.
pub async fn check_status(who: &str, resp: reqwest::Response) -> Result<reqwest::Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    Err(http_error(who, status, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_chunks_split_mid_line_and_mid_character() {
        let full = "data: {\"a\":\"héllo\"}\n\ndata: [DONE]\n\n"
            .as_bytes()
            .to_vec();
        for cut in 1..full.len() {
            let mut p = SseParser::new();
            let mut got = p.push(&full[..cut]);
            got.extend(p.push(&full[cut..]));
            got.extend(p.finish());
            assert_eq!(got.len(), 2, "cut at {cut}");
            assert_eq!(got[0].data, "{\"a\":\"héllo\"}");
            assert_eq!(got[1].data, "[DONE]");
        }
    }

    #[test]
    fn sse_handles_crlf_events_comments_and_multiline_data() {
        let mut p = SseParser::new();
        let got = p.push(b": keep-alive\r\nevent: content_block_delta\r\ndata: one\r\ndata: two\r\n\r\ndata: tail");
        assert_eq!(
            got,
            vec![SseEvent {
                event: Some("content_block_delta".into()),
                data: "one\ntwo".into()
            }]
        );
        let rest = p.finish();
        assert_eq!(
            rest,
            vec![SseEvent {
                event: None,
                data: "tail".into()
            }]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn batcher_emits_at_most_once_per_window() {
        let mut b = Batcher::default();
        let mut emitted = Vec::new();
        let start = Instant::now();
        // a token every 10 ms for 500 ms
        for i in 0..50 {
            if let Some(d) = b.push(Delta {
                text: format!("t{i} "),
                reasoning: String::new(),
            }) {
                emitted.push((Instant::now() - start, d));
            }
            tokio::time::advance(Duration::from_millis(10)).await;
        }
        if let Some(d) = b.flush() {
            emitted.push((Instant::now() - start, d));
        }
        // 500 ms / 50 ms = 10 windows (+ the final flush)
        assert!(emitted.len() <= 11, "got {}", emitted.len());
        assert!(emitted.len() >= 9);
        for w in emitted[..emitted.len() - 1].windows(2) {
            assert!(w[1].0 - w[0].0 >= BATCH_WINDOW);
        }
        let all: String = emitted.iter().map(|(_, d)| d.text.clone()).collect();
        assert!(all.starts_with("t0 t1 ") && all.ends_with("t49 "));
        assert_eq!(emitted[0].0, Duration::ZERO, "first words go out at once");
    }

    #[test]
    fn pictures_become_a_note_for_models_that_cannot_see() {
        let mut m = vec![WireMessage {
            role: WireRole::User,
            parts: vec![
                WirePart::Text("what is this?".into()),
                WirePart::Image {
                    name: "cat.png".into(),
                    mime: "image/png".into(),
                    data: "AAAA".into(),
                },
            ],
        }];
        degrade_images(&mut m);
        assert_eq!(
            m[0].parts[1],
            WirePart::Text("[picture: cat.png, not shown to this model]".into())
        );
    }

    #[test]
    fn http_errors_are_plain_and_never_contain_the_key() {
        let e = http_error(
            "OpenAI",
            401,
            r#"{"error":{"message":"Incorrect API key provided: sk-abc"}}"#,
        );
        assert!(e.message().contains("didn't accept the key"));
        assert_eq!(e.code(), "provider");
    }
}
