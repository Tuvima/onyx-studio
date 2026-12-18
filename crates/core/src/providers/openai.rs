//! OpenAI Chat Completions, and the shared OpenAI-format code used by OpenRouter, other compatible servers
//! and the local Basalt server.

use super::{guess_reads_images, http_client, CloudModel, Provider};
use crate::chat_stream::{
    check_status, drive_sse, http_error, ChatOptions, Delta, DeltaFn, StreamOutcome, ToolCall, WireMessage,
    WirePart, WireRole,
};
use crate::error::{OnyxError, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

const DEFAULT_BASE: &str = "https://api.openai.com/v1";

fn data_url(mime: &str, data: &str) -> String {
    format!("data:{mime};base64,{data}")
}

/// Converts neutral messages to the OpenAI format (pictures as data URLs, documents as `file` parts).
pub fn to_openai_messages(messages: &[WireMessage]) -> Vec<Value> {
    messages
        .iter()
        .flat_map(|m| -> Vec<Value> {
            if m.role == WireRole::Tool {
                // One `tool` message per result.
                return m
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        WirePart::ToolResult { call_id, content, .. } => {
                            Some(json!({"role": "tool", "tool_call_id": call_id, "content": content}))
                        }
                        _ => None,
                    })
                    .collect();
            }
            let calls: Vec<Value> = m
                .parts
                .iter()
                .filter_map(|p| match p {
                    WirePart::ToolCall(c) => Some(json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}})),
                    _ => None,
                })
                .collect();
            if !calls.is_empty() && m.role == WireRole::Assistant {
                let text: Vec<&str> = m
                    .parts
                    .iter()
                    .filter_map(|p| if let WirePart::Text(t) = p { Some(t.as_str()) } else { None })
                    .collect();
                let content = if text.is_empty() { Value::Null } else { json!(text.join("\n\n")) };
                return vec![json!({"role": "assistant", "content": content, "tool_calls": calls})];
            }
            let role = match m.role {
                WireRole::System => "system",
                WireRole::User => "user",
                WireRole::Assistant | WireRole::Tool => "assistant",
            };
            let only_text = m.parts.iter().all(|p| matches!(p, WirePart::Text(_)));
            if only_text || m.role != WireRole::User {
                let text: Vec<&str> = m
                    .parts
                    .iter()
                    .filter_map(|p| if let WirePart::Text(t) = p { Some(t.as_str()) } else { None })
                    .collect();
                return vec![json!({"role": role, "content": text.join("\n\n")})];
            }
            let parts: Vec<Value> = m
                .parts
                .iter()
                .map(|p| match p {
                    WirePart::Text(t) => json!({"type": "text", "text": t}),
                    WirePart::Image { mime, data, .. } => json!({"type": "image_url", "image_url": {"url": data_url(mime, data)}}),
                    WirePart::Document { name, mime, data } => json!({"type": "file", "file": {"filename": name, "file_data": data_url(mime, data)}}),
                    WirePart::ToolCall(_) | WirePart::ToolResult { .. } => json!({"type": "text", "text": ""}),
                })
                .collect();
            vec![json!({"role": role, "content": parts})]
        })
        .collect()
}

/// What an OpenAI-format server accepts.
#[derive(Clone, Copy)]
pub struct Flavor {
    pub usage: bool,
    pub reasoning_effort: bool,
    /// OpenRouter takes `reasoning: {effort}` instead.
    pub nested_reasoning: bool,
}

/// The request body.
pub fn build_body(
    model: &str,
    messages: &[WireMessage],
    options: &ChatOptions,
    flavor: Flavor,
) -> Value {
    let mut body =
        json!({"model": model, "messages": to_openai_messages(messages), "stream": true});
    if flavor.usage {
        body["stream_options"] = json!({"include_usage": true});
    }
    if let Some(e) = options
        .reasoning_effort
        .as_deref()
        .filter(|e| !e.is_empty())
    {
        if flavor.reasoning_effort {
            body["reasoning_effort"] = json!(e);
        } else if flavor.nested_reasoning {
            body["reasoning"] = json!({"effort": e});
        }
    }
    if let Some(t) = options.temperature {
        body["temperature"] = json!(t);
    }
    if !options.tools.is_empty() {
        body["tools"] = json!(options
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect::<Vec<_>>());
    } else if let Some(f) = &options.response_format {
        // P36: the exact answer format. Not combined with tools, which some servers refuse.
        body["response_format"] = f.openai_value();
    }
    body
}

/// A piece of a tool call in a stream (fragments share an `index`).
#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct ToolFragment {
    pub index: usize,
    pub id: Option<String>,
    pub name: Option<String>,
    pub arguments: String,
}

/// One parsed stream chunk.
#[derive(Debug, Default, PartialEq)]
pub struct Chunk {
    pub delta: Delta,
    pub tokens: Option<u64>,
    pub done: bool,
    pub tool_fragments: Vec<ToolFragment>,
}

/// Parses the `data:` payload of one OpenAI-format event.
pub fn parse_chunk(who: &str, data: &str) -> Result<Chunk> {
    if data.trim() == "[DONE]" {
        return Ok(Chunk {
            done: true,
            ..Default::default()
        });
    }
    let v: Value = serde_json::from_str(data).map_err(|_| {
        OnyxError::Provider(format!("{who} sent something Onyx Studio couldn't read."))
    })?;
    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        let msg = err["message"]
            .as_str()
            .or_else(|| err.as_str())
            .unwrap_or("it stopped without saying why");
        return Err(OnyxError::Provider(format!(
            "{who} stopped the answer: {msg}"
        )));
    }
    let delta = &v["choices"][0]["delta"];
    let text = delta["content"].as_str().unwrap_or_default().to_string();
    let reasoning = delta["reasoning_content"]
        .as_str()
        .or_else(|| delta["reasoning"].as_str())
        .unwrap_or_default()
        .to_string();
    let tool_fragments = delta["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, t)| ToolFragment {
            index: t["index"].as_u64().map(|x| x as usize).unwrap_or(i),
            id: t["id"].as_str().filter(|x| !x.is_empty()).map(String::from),
            name: t["function"]["name"].as_str().filter(|x| !x.is_empty()).map(String::from),
            arguments: t["function"]["arguments"].as_str().unwrap_or_default().to_string(),
        })
        .collect();
    Ok(Chunk {
        delta: Delta { text, reasoning },
        tokens: v["usage"]["completion_tokens"].as_u64(),
        done: false,
        tool_fragments,
    })
}

/// Joins streamed fragments into whole tool calls (calls without a name are dropped).
pub fn join_fragments(frags: Vec<ToolFragment>) -> Vec<ToolCall> {
    let mut by: std::collections::BTreeMap<usize, ToolFragment> = std::collections::BTreeMap::new();
    for f in frags {
        let e = by.entry(f.index).or_insert_with(|| ToolFragment { index: f.index, ..Default::default() });
        if f.id.is_some() {
            e.id = f.id;
        }
        if f.name.is_some() {
            e.name = f.name;
        }
        e.arguments.push_str(&f.arguments);
    }
    by.into_values()
        .filter_map(|f| {
            Some(ToolCall {
                id: f.id.unwrap_or_default(),
                name: f.name?,
                arguments: f.arguments,
                thought_signature: None,
            })
        })
        .collect()
}

/// Posts a streaming request and feeds pieces to `cb`.
pub(crate) async fn stream_openai_format(
    client: &reqwest::Client,
    who: &str,
    url: &str,
    bearer: Option<&str>,
    body: Value,
    cb: DeltaFn<'_>,
    cancel: &CancellationToken,
) -> Result<StreamOutcome> {
    let mut req = client.post(url).json(&body);
    if let Some(k) = bearer.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(OnyxError::Cancelled),
        r = req.send() => r.map_err(|e| OnyxError::Provider(format!("Couldn't reach {who}: {}", e.without_url())))?,
    };
    let resp = if !resp.status().is_success()
        && body.get("response_format").is_some()
        && matches!(resp.status().as_u16(), 400 | 422)
    {
        // The server turned the request down and the only unusual thing in it is the answer format.
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        let detail = match http_error(who, status, &text) {
            OnyxError::Provider(m) => m,
            other => other.message(),
        };
        return Err(OnyxError::Provider(format!(
            "{who} refused the exact answer format you chose. Switch Answer format back to Text (Settings > Advanced) or pick another model. {detail}"
        )));
    } else {
        check_status(who, resp).await?
    };
    let mut tokens = None;
    let mut frags: Vec<ToolFragment> = Vec::new();
    drive_sse(resp, cancel, |ev| {
        let chunk = parse_chunk(who, &ev.data)?;
        if chunk.tokens.is_some() {
            tokens = chunk.tokens;
        }
        frags.extend(chunk.tool_fragments.iter().cloned());
        if !chunk.delta.is_empty() {
            cb(chunk.delta);
        }
        Ok(!chunk.done)
    })
    .await?;
    Ok(StreamOutcome {
        tokens,
        tool_calls: join_fragments(frags),
    })
}

/// Reads `{ data: [{id,...}] }` model lists.
pub(crate) async fn get_json(
    client: &reqwest::Client,
    who: &str,
    url: &str,
    bearer: Option<&str>,
) -> Result<Value> {
    let mut req = client.get(url);
    if let Some(k) = bearer.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| OnyxError::Provider(format!("Couldn't reach {who}: {}", e.without_url())))?;
    let resp = check_status(who, resp).await?;
    resp.json().await.map_err(|_| {
        OnyxError::Provider(format!(
            "{who} sent a model list Onyx Studio couldn't read."
        ))
    })
}

/// Like [`get_json`] with arbitrary headers (for providers that don't use a bearer token).
pub(crate) async fn get_json_with(
    client: &reqwest::Client,
    who: &str,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Value> {
    let mut req = client.get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| OnyxError::Provider(format!("Couldn't reach {who}: {}", e.without_url())))?;
    let resp = check_status(who, resp).await?;
    resp.json().await.map_err(|_| {
        OnyxError::Provider(format!(
            "{who} sent a model list Onyx Studio couldn't read."
        ))
    })
}

/// OpenAI's own service.
pub struct OpenAi {
    base: String,
    client: reqwest::Client,
}

impl OpenAi {
    pub fn new(base: Option<String>) -> Self {
        OpenAi {
            base: base.unwrap_or_else(|| DEFAULT_BASE.into()),
            client: http_client(),
        }
    }
}

fn is_chat_model(id: &str) -> bool {
    let id = id.to_lowercase();
    let chat_like = id.starts_with("gpt-")
        || id.starts_with("chatgpt-")
        || (id.starts_with('o') && id.as_bytes().get(1).is_some_and(|c| c.is_ascii_digit()));
    chat_like
        && ![
            "embedding",
            "whisper",
            "tts",
            "dall-e",
            "moderation",
            "realtime",
            "audio",
            "transcribe",
            "image",
            "search",
            "instruct",
        ]
        .iter()
        .any(|k| id.contains(k))
}

#[async_trait]
impl Provider for OpenAi {
    async fn generate_image(
        &self,
        key: &str,
        model: &str,
        prompt: &str,
    ) -> Result<crate::images::GeneratedImage> {
        crate::images::openai(&self.client, &self.base, key, model, prompt).await
    }

    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        let v = get_json(
            &self.client,
            "OpenAI",
            &format!("{}/models", self.base),
            Some(key),
        )
        .await?;
        let mut models: Vec<CloudModel> = v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m["id"].as_str())
                    .filter(|id| is_chat_model(id))
                    .map(|id| CloudModel::new(id, id, guess_reads_images(id)))
                    .collect()
            })
            .unwrap_or_default();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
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
        let body = build_body(
            model,
            messages,
            options,
            Flavor {
                usage: true,
                reasoning_effort: true,
                nested_reasoning: false,
            },
        );
        stream_openai_format(
            &self.client,
            "OpenAI",
            &format!("{}/chat/completions", self.base),
            Some(key),
            body,
            cb,
            cancel,
        )
        .await
    }
}

/// The local Basalt server (`http://127.0.0.1:<port>`); the key is only needed when sharing is on.
pub struct Local {
    base: String,
    client: reqwest::Client,
}

impl Local {
    /// `base` is the server address without `/v1`.
    pub fn new(base: &str) -> Self {
        Local {
            base: base.trim_end_matches('/').to_string(),
            client: http_client(),
        }
    }
}

#[async_trait]
impl Provider for Local {
    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        let v = get_json(
            &self.client,
            "Your AI",
            &format!("{}/v1/models", self.base),
            Some(key),
        )
        .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m["id"].as_str())
                    .map(|id| CloudModel::new(id, id, true))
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
        let body = build_body(
            model,
            messages,
            options,
            Flavor {
                usage: true,
                reasoning_effort: true,
                nested_reasoning: false,
            },
        );
        stream_openai_format(
            &self.client,
            "Your AI",
            &format!("{}/v1/chat/completions", self.base),
            Some(key),
            body,
            cb,
            cancel,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn user_with_picture() -> Vec<WireMessage> {
        vec![
            WireMessage::text(WireRole::System, "Be brief."),
            WireMessage {
                role: WireRole::User,
                parts: vec![
                    WirePart::Text("What is this?".into()),
                    WirePart::Image {
                        name: "a.png".into(),
                        mime: "image/png".into(),
                        data: "QUJD".into(),
                    },
                    WirePart::Document {
                        name: "n.pdf".into(),
                        mime: "application/pdf".into(),
                        data: "REVG".into(),
                    },
                ],
            },
            WireMessage::text(WireRole::Assistant, "A cat."),
        ]
    }

    #[test]
    fn converts_history_to_openai_format() {
        let v = to_openai_messages(&user_with_picture());
        assert_eq!(v[0], json!({"role":"system","content":"Be brief."}));
        assert_eq!(
            v[1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUJD"
        );
        assert_eq!(v[1]["content"][2]["file"]["filename"], "n.pdf");
        assert_eq!(
            v[1]["content"][2]["file"]["file_data"],
            "data:application/pdf;base64,REVG"
        );
        assert_eq!(v[2], json!({"role":"assistant","content":"A cat."}));
    }

    #[test]
    fn body_carries_effort_and_temperature() {
        let o = ChatOptions {
            reasoning_effort: Some("high".into()),
            temperature: Some(0.5),
            ..Default::default()
        };
        let b = build_body(
            "m",
            &[],
            &o,
            Flavor {
                usage: true,
                reasoning_effort: true,
                nested_reasoning: false,
            },
        );
        assert_eq!(b["reasoning_effort"], "high");
        assert_eq!(b["stream_options"]["include_usage"], true);
        let b = build_body(
            "m",
            &[],
            &o,
            Flavor {
                usage: false,
                reasoning_effort: false,
                nested_reasoning: true,
            },
        );
        assert_eq!(b["reasoning"]["effort"], "high");
        assert!(b.get("reasoning_effort").is_none());
    }

    #[test]
    fn parses_content_reasoning_usage_and_done() {
        let c = parse_chunk(
            "x",
            r#"{"choices":[{"delta":{"content":"Hi","reasoning_content":"hmm"}}]}"#,
        )
        .unwrap();
        assert_eq!(
            c.delta,
            Delta {
                text: "Hi".into(),
                reasoning: "hmm".into()
            }
        );
        let c = parse_chunk("x", r#"{"choices":[{"delta":{"reasoning":"r"}}]}"#).unwrap();
        assert_eq!(c.delta.reasoning, "r");
        let c = parse_chunk("x", r#"{"choices":[],"usage":{"completion_tokens":7}}"#).unwrap();
        assert_eq!(c.tokens, Some(7));
        assert!(parse_chunk("x", "[DONE]").unwrap().done);
        assert!(parse_chunk("x", r#"{"error":{"message":"overloaded"}}"#).is_err());
    }

    #[tokio::test]
    async fn openai_streams_and_lists_models() {
        let server = MockServer::start().await;
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer k"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"data":[{"id":"gpt-4o-mini"},{"id":"whisper-1"},{"id":"o3"}]}),
            ))
            .mount(&server)
            .await;
        let p = OpenAi::new(Some(server.uri()));
        let ids: Vec<_> = p
            .list_models("k")
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, vec!["gpt-4o-mini", "o3"]);
        let got = Mutex::new(String::new());
        let out = p
            .stream_chat(
                "k",
                "gpt-4o-mini",
                &user_with_picture(),
                &ChatOptions::default(),
                &|d| got.lock().unwrap().push_str(&d.text),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(*got.lock().unwrap(), "Hello");
        assert_eq!(out.tokens, Some(2));
        let sent: Value = serde_json::from_slice(
            &server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .unwrap()
                .body,
        )
        .unwrap();
        assert_eq!(sent["stream"], true);
        assert_eq!(sent["messages"][1]["content"][1]["type"], "image_url");
    }

    #[tokio::test]
    async fn local_server_uses_v1_and_cancel_stops_the_stream() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n")
                    .set_delay(std::time::Duration::from_secs(5)),
            )
            .mount(&server)
            .await;
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            c2.cancel();
        });
        let r = Local::new(&server.uri())
            .stream_chat("", "m", &[], &ChatOptions::default(), &|_| {}, &cancel)
            .await;
        assert!(matches!(r, Err(OnyxError::Cancelled)));
    }

    fn spec() -> crate::chat_stream::ToolSpec {
        crate::chat_stream::ToolSpec {
            name: "calculator".into(),
            description: "d".into(),
            parameters: json!({"type":"object"}),
        }
    }

    #[test]
    fn p33_tools_go_in_the_body_and_calls_and_results_round_trip() {
        let o = ChatOptions { tools: vec![spec()], ..Default::default() };
        let msgs = vec![
            WireMessage::text(WireRole::User, "1+1?"),
            WireMessage {
                role: WireRole::Assistant,
                parts: vec![WirePart::ToolCall(ToolCall { id: "c1".into(), name: "calculator".into(), arguments: "{\"expression\":\"1+1\"}".into(), thought_signature: None })],
            },
            WireMessage {
                role: WireRole::Tool,
                parts: vec![WirePart::ToolResult { call_id: "c1".into(), name: "calculator".into(), content: "2".into() }],
            },
        ];
        let b = build_body("m", &msgs, &o, Flavor { usage: false, reasoning_effort: false, nested_reasoning: false });
        assert_eq!(b["tools"][0]["function"]["name"], "calculator");
        assert_eq!(b["messages"][1]["tool_calls"][0]["id"], "c1");
        assert!(b["messages"][1]["content"].is_null());
        assert_eq!(b["messages"][2], json!({"role":"tool","tool_call_id":"c1","content":"2"}));
        let none = build_body("m", &[], &ChatOptions::default(), Flavor { usage: false, reasoning_effort: false, nested_reasoning: false });
        assert!(none.get("tools").is_none());
    }

    #[tokio::test]
    async fn p33_streamed_tool_call_fragments_are_joined() {
        let server = MockServer::start().await;
        let sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c9\",\"function\":{\"name\":\"calculator\",\"arguments\":\"{\\\"expres\"}}]}}]}\n\ndata: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"sion\\\":\\\"2*3\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n";
        Mock::given(method("POST")).and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse))
            .mount(&server).await;
        let p = OpenAi::new(Some(server.uri()));
        let out = p
            .stream_chat("k", "gpt-4o", &[], &ChatOptions { tools: vec![spec()], ..Default::default() }, &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0].id, "c9");
        assert_eq!(out.tool_calls[0].arguments, "{\"expression\":\"2*3\"}");
    }


    #[test]
    fn p36_response_format_goes_in_the_body_but_not_with_tools() {
        use crate::chat_stream::ResponseFormat;
        let f = Flavor { usage: false, reasoning_effort: false, nested_reasoning: false };
        let o = ChatOptions { response_format: Some(ResponseFormat::Json), ..Default::default() };
        assert_eq!(build_body("m", &[], &o, f)["response_format"]["type"], "json_object");
        let o = ChatOptions { response_format: Some(ResponseFormat::Schema(json!({"type":"object"}))), ..Default::default() };
        assert_eq!(build_body("m", &[], &o, f)["response_format"]["json_schema"]["schema"]["type"], "object");
        let o = ChatOptions { response_format: Some(ResponseFormat::Json), tools: vec![spec()], ..Default::default() };
        assert!(build_body("m", &[], &o, f).get("response_format").is_none());
        assert!(build_body("m", &[], &ChatOptions::default(), f).get("response_format").is_none());
    }
}
