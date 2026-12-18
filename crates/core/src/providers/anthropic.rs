//! Anthropic Messages API (`anthropic-version: 2023-06-01`).

use super::openai::get_json_with;
use super::{http_client, CloudModel, Provider};
use crate::chat_stream::{
    check_status, drive_sse, ChatOptions, Delta, DeltaFn, StreamOutcome, ToolCall, WireMessage,
    WirePart, WireRole,
};
use crate::error::{OnyxError, Result};
use async_trait::async_trait;
use base64::Engine;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

const DEFAULT_BASE: &str = "https://api.anthropic.com";
const VERSION: &str = "2023-06-01";

pub struct Anthropic {
    base: String,
    client: reqwest::Client,
}

impl Anthropic {
    pub fn new(base: Option<String>) -> Self {
        Anthropic {
            base: base.unwrap_or_else(|| DEFAULT_BASE.into()),
            client: http_client(),
        }
    }
}

fn readable_text(mime: &str, data: &str) -> Option<String> {
    let texty = mime.starts_with("text/")
        || mime == "application/json"
        || mime.ends_with("+json")
        || mime.ends_with("+xml");
    if !texty {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// Converts neutral messages: system messages become the top-level `system` text.
pub fn to_anthropic(messages: &[WireMessage]) -> (Option<String>, Vec<Value>) {
    let mut system = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for m in messages {
        if m.role == WireRole::System {
            for p in &m.parts {
                if let WirePart::Text(t) = p {
                    system.push(t.clone());
                }
            }
            continue;
        }
        let blocks: Vec<Value> = m
            .parts
            .iter()
            .filter_map(|p| match p {
                WirePart::Text(t) if t.trim().is_empty() => None,
                WirePart::Text(t) => Some(json!({"type": "text", "text": t})),
                WirePart::Image { mime, data, .. } => Some(json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}})),
                WirePart::Document { name, mime, data } if mime == "application/pdf" => {
                    Some(json!({"type": "document", "title": name, "source": {"type": "base64", "media_type": mime, "data": data}}))
                }
                WirePart::Document { name, mime, data } => Some(match readable_text(mime, data) {
                    Some(text) => json!({"type": "text", "text": format!("[file: {name}]\n{text}")}),
                    None => json!({"type": "text", "text": format!("[document: {name}, not shown to this model]")}),
                }),
                WirePart::ToolCall(c) => Some(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": serde_json::from_str::<Value>(&c.arguments).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))})),
                WirePart::ToolResult { call_id, content, .. } => Some(json!({"type": "tool_result", "tool_use_id": call_id, "content": content})),
            })
            .collect();
        if blocks.is_empty() {
            continue;
        }
        let role = if m.role == WireRole::Assistant {
            "assistant"
        } else {
            "user"
        };
        out.push(json!({"role": role, "content": blocks}));
    }
    ((!system.is_empty()).then(|| system.join("\n\n")), out)
}

fn thinking_budget(effort: &str) -> Option<u32> {
    match effort {
        "low" | "minimal" => Some(2048),
        "medium" => Some(8192),
        "high" | "max" | "xhigh" => Some(16384),
        _ => None,
    }
}

/// The request body.
pub fn build_body(model: &str, messages: &[WireMessage], options: &ChatOptions) -> Value {
    // Anthropic rejects tool_use / tool_result blocks when the request offers no tools, so with tools off
    // earlier tool steps are told as plain text.
    let as_text;
    let messages = if options.tools.is_empty() && crate::chat_stream::has_tool_history(messages) {
        as_text = crate::chat_stream::tool_history_as_text(messages);
        &as_text[..]
    } else {
        messages
    };
    let (system, msgs) = to_anthropic(messages);
    // Thinking blocks would have to be sent back with every tool result; they are not kept, so thinking is
    // left off while tools are in use.
    let budget = options
        .reasoning_effort
        .as_deref()
        .and_then(thinking_budget)
        .filter(|_| options.tools.is_empty());
    let mut body = json!({"model": model, "max_tokens": 8192 + budget.unwrap_or(0), "stream": true, "messages": msgs});
    if let Some(s) = system {
        body["system"] = json!(s);
    }
    if !options.tools.is_empty() {
        body["tools"] = json!(options
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
            .collect::<Vec<_>>());
    }
    if let Some(b) = budget {
        body["thinking"] = json!({"type": "enabled", "budget_tokens": b});
    } else if let Some(t) = options.temperature {
        // Temperature cannot be combined with extended thinking.
        body["temperature"] = json!(t);
    }
    body
}

#[async_trait]
impl Provider for Anthropic {
    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        let headers = [("x-api-key", key), ("anthropic-version", VERSION)];
        let v = get_json_with(
            &self.client,
            "Anthropic",
            &format!("{}/v1/models?limit=100", self.base),
            &headers,
        )
        .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        m["id"].as_str().map(|id| {
                            CloudModel::new(id, m["display_name"].as_str().unwrap_or(id), true)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn stream_chat(
        &self,
        key: &str,
        model: &str,
        messages: &[WireMessage],
        options: &ChatOptions,
        cb: DeltaFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<StreamOutcome> {
        if options.response_format.is_some() && options.tools.is_empty() {
            return Err(OnyxError::Invalid(
                "Claude can't be held to an exact answer format from Onyx Studio. Set Answer format to Text in Settings > Advanced, or choose another model.".into(),
            ));
        }
        let req = self
            .client
            .post(format!("{}/v1/messages", self.base))
            .header("x-api-key", key)
            .header("anthropic-version", VERSION)
            .json(&build_body(model, messages, options));
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(OnyxError::Cancelled),
            r = req.send() => r.map_err(|e| OnyxError::Provider(format!("Couldn't reach Anthropic: {}", e.without_url())))?,
        };
        let resp = check_status("Anthropic", resp).await?;
        let mut tokens = None;
        // Tool calls arrive as a start block (id, name) then pieces of JSON text, per block index.
        let mut tools: std::collections::BTreeMap<u64, ToolCall> = std::collections::BTreeMap::new();
        drive_sse(resp, cancel, |ev| {
            let v: Value = serde_json::from_str(&ev.data).map_err(|_| {
                OnyxError::Provider("Anthropic sent something Onyx Studio couldn't read.".into())
            })?;
            match v["type"]
                .as_str()
                .or(ev.event.as_deref())
                .unwrap_or_default()
            {
                "content_block_start" if v["content_block"]["type"] == "tool_use" => {
                    let b = &v["content_block"];
                    tools.insert(
                        v["index"].as_u64().unwrap_or(0),
                        ToolCall {
                            id: b["id"].as_str().unwrap_or_default().into(),
                            name: b["name"].as_str().unwrap_or_default().into(),
                            arguments: String::new(),
                            thought_signature: None,
                        },
                    );
                }
                "content_block_delta" if v["delta"]["type"] == "input_json_delta" => {
                    if let Some(c) = tools.get_mut(&v["index"].as_u64().unwrap_or(0)) {
                        c.arguments.push_str(v["delta"]["partial_json"].as_str().unwrap_or_default());
                    }
                }
                "content_block_delta" => {
                    let d = &v["delta"];
                    let delta = Delta {
                        text: d["text"].as_str().unwrap_or_default().into(),
                        reasoning: d["thinking"].as_str().unwrap_or_default().into(),
                    };
                    if !delta.is_empty() {
                        cb(delta);
                    }
                }
                "message_delta" => tokens = v["usage"]["output_tokens"].as_u64().or(tokens),
                "message_stop" => return Ok(false),
                "error" => {
                    let msg = v["error"]["message"]
                        .as_str()
                        .unwrap_or("it stopped without saying why");
                    return Err(OnyxError::Provider(format!(
                        "Anthropic stopped the answer: {msg}"
                    )));
                }
                _ => {}
            }
            Ok(true)
        })
        .await?;
        Ok(StreamOutcome {
            tokens,
            tool_calls: tools.into_values().filter(|c| !c.name.is_empty()).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn history() -> Vec<WireMessage> {
        vec![
            WireMessage::text(WireRole::System, "Project rules."),
            WireMessage {
                role: WireRole::User,
                parts: vec![
                    WirePart::Document {
                        name: "notes.txt".into(),
                        mime: "text/plain".into(),
                        data: base64::engine::general_purpose::STANDARD.encode("hello notes"),
                    },
                    WirePart::Document {
                        name: "a.pdf".into(),
                        mime: "application/pdf".into(),
                        data: "UERG".into(),
                    },
                    WirePart::Image {
                        name: "c.png".into(),
                        mime: "image/png".into(),
                        data: "QUJD".into(),
                    },
                    WirePart::Text("Summarise".into()),
                ],
            },
        ]
    }

    #[test]
    fn system_goes_top_level_and_files_convert() {
        let (system, msgs) = to_anthropic(&history());
        assert_eq!(system.as_deref(), Some("Project rules."));
        assert_eq!(msgs.len(), 1);
        let c = &msgs[0]["content"];
        assert_eq!(c[0]["text"], "[file: notes.txt]\nhello notes");
        assert_eq!(c[1]["type"], "document");
        assert_eq!(c[2]["source"]["media_type"], "image/png");
    }

    #[test]
    fn thinking_replaces_temperature() {
        let b = build_body(
            "m",
            &[],
            &ChatOptions {
                reasoning_effort: Some("medium".into()),
                temperature: Some(0.2),
                ..Default::default()
            },
        );
        assert_eq!(b["thinking"]["budget_tokens"], 8192);
        assert!(b.get("temperature").is_none());
        assert!(b["max_tokens"].as_u64().unwrap() > 8192);
        let b = build_body(
            "m",
            &[],
            &ChatOptions {
                reasoning_effort: None,
                temperature: Some(0.2),
                ..Default::default()
            },
        );
        assert!(b["temperature"].as_f64().unwrap() > 0.19 && b.get("thinking").is_none());
    }

    #[tokio::test]
    async fn streams_content_block_deltas() {
        let server = MockServer::start().await;
        let sse = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hm\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":9}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .and(header("x-api-key", "k"))
            .and(header("anthropic-version", "2023-06-01"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("x-api-key", "k"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"data":[{"id":"claude-sonnet-5-5","display_name":"Claude Sonnet 5.5"}]}),
            ))
            .mount(&server)
            .await;
        let p = Anthropic::new(Some(server.uri()));
        assert_eq!(
            p.list_models("k").await.unwrap()[0].name,
            "Claude Sonnet 5.5"
        );
        let got = Mutex::new((String::new(), String::new()));
        let out = p
            .stream_chat(
                "k",
                "claude-sonnet-5-5",
                &history(),
                &ChatOptions::default(),
                &|d| {
                    let mut g = got.lock().unwrap();
                    g.0 += &d.text;
                    g.1 += &d.reasoning;
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(*got.lock().unwrap(), ("Hi".to_string(), "hm".to_string()));
        assert_eq!(out.tokens, Some(9));
    }

    #[test]
    fn p33_tools_use_the_anthropic_shapes_and_thinking_stays_off() {
        use crate::chat_stream::{ToolCall, ToolSpec};
        let o = ChatOptions {
            reasoning_effort: Some("high".into()),
            tools: vec![ToolSpec { name: "calculator".into(), description: "d".into(), parameters: json!({"type":"object"}) }],
            ..Default::default()
        };
        let msgs = vec![
            WireMessage::text(WireRole::User, "hi"),
            WireMessage { role: WireRole::Assistant, parts: vec![WirePart::ToolCall(ToolCall { id: "t1".into(), name: "calculator".into(), arguments: "{\"expression\":\"1\"}".into(), thought_signature: None })] },
            WireMessage { role: WireRole::Tool, parts: vec![WirePart::ToolResult { call_id: "t1".into(), name: "calculator".into(), content: "1".into() }] },
        ];
        let b = build_body("m", &msgs, &o);
        assert_eq!(b["tools"][0]["input_schema"]["type"], "object");
        assert!(b.get("thinking").is_none());
        assert_eq!(b["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(b["messages"][1]["content"][0]["input"]["expression"], "1");
        assert_eq!(b["messages"][2]["role"], "user");
        assert_eq!(b["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(b["messages"][2]["content"][0]["tool_use_id"], "t1");
        // Tools off in a chat that used them: no tool blocks (Anthropic would reject them), the steps are told as text.
        let b = build_body("m", &msgs, &ChatOptions::default());
        assert!(b.get("tools").is_none());
        let sent = b["messages"].to_string();
        assert!(!sent.contains("tool_use") && !sent.contains("tool_result"), "{sent}");
        assert!(sent.contains("[Used tool calculator:") && sent.contains("[Result of calculator: 1]"), "{sent}");
    }


    #[tokio::test]
    async fn p36_claude_says_it_cannot_hold_an_exact_format_before_any_request() {
        let p = Anthropic::new(Some("http://127.0.0.1:1".into()));
        let o = ChatOptions { response_format: Some(crate::chat_stream::ResponseFormat::Json), ..Default::default() };
        let e = p.stream_chat("k", "m", &[], &o, &|_| {}, &CancellationToken::new()).await.unwrap_err();
        assert!(e.message().contains("exact answer format"), "{}", e.message());
    }
}
