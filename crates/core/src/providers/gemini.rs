//! Google Gemini (`streamGenerateContent?alt=sse`). The key travels in a header, never in the address.

use super::openai::get_json_with;
use super::{http_client, CloudModel, Provider};
use crate::chat_stream::{
    check_status, drive_sse, ChatOptions, Delta, DeltaFn, StreamOutcome, ToolCall, WireMessage,
    WirePart, WireRole,
};
use crate::error::{OnyxError, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

const DEFAULT_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

pub struct Gemini {
    base: String,
    client: reqwest::Client,
}

impl Gemini {
    pub fn new(base: Option<String>) -> Self {
        Gemini {
            base: base.unwrap_or_else(|| DEFAULT_BASE.into()),
            client: http_client(),
        }
    }
}

/// Converts neutral messages to `(systemInstruction, contents)`.
pub fn to_gemini(messages: &[WireMessage]) -> (Option<Value>, Vec<Value>) {
    let mut system = Vec::new();
    let mut contents = Vec::new();
    for m in messages {
        if m.role == WireRole::System {
            for p in &m.parts {
                if let WirePart::Text(t) = p {
                    system.push(json!({"text": t}));
                }
            }
            continue;
        }
        let parts: Vec<Value> = m
            .parts
            .iter()
            .filter_map(|p| match p {
                WirePart::Text(t) if t.is_empty() => None,
                WirePart::Text(t) => Some(json!({"text": t})),
                WirePart::Image { mime, data, .. } | WirePart::Document { mime, data, .. } => {
                    Some(json!({"inline_data": {"mime_type": mime, "data": data}}))
                }
                WirePart::ToolCall(c) => {
                    let mut part = json!({"functionCall": {"name": c.name, "args": serde_json::from_str::<Value>(&c.arguments).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))}});
                    // The signature travels in the same part as the call, exactly as Gemini sent it.
                    if let Some(sig) = &c.thought_signature {
                        part["thoughtSignature"] = json!(sig);
                    }
                    Some(part)
                }
                WirePart::ToolResult { name, content, .. } => Some(json!({"functionResponse": {"name": name, "response": {"content": content}}})),
            })
            .collect();
        if parts.is_empty() {
            continue;
        }
        contents.push(json!({"role": if m.role == WireRole::Assistant { "model" } else { "user" }, "parts": parts}));
    }
    (
        (!system.is_empty()).then(|| json!({"parts": system})),
        contents,
    )
}

/// The request body.
pub fn build_body(messages: &[WireMessage], options: &ChatOptions) -> Value {
    // Without tools in the request, earlier tool steps are told as plain text (Gemini checks that every function
    // call it sees was declared).
    let as_text;
    let messages = if options.tools.is_empty() && crate::chat_stream::has_tool_history(messages) {
        as_text = crate::chat_stream::tool_history_as_text(messages);
        &as_text[..]
    } else {
        messages
    };
    let (system, contents) = to_gemini(messages);
    let mut body = json!({"contents": contents});
    if let Some(s) = system {
        body["systemInstruction"] = s;
    }
    if !options.tools.is_empty() {
        body["tools"] = json!([{"functionDeclarations": options
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.parameters}))
            .collect::<Vec<_>>()}]);
    }
    let mut gen = json!({});
    if let Some(t) = options.temperature {
        gen["temperature"] = json!(t);
    }
    let budget = match options.reasoning_effort.as_deref() {
        Some("low" | "minimal") => Some(1024),
        Some("medium") => Some(8192),
        Some("high" | "max" | "xhigh") => Some(24576),
        _ => None,
    };
    if let Some(b) = budget {
        gen["thinkingConfig"] = json!({"includeThoughts": true, "thinkingBudget": b});
    }
    if options.tools.is_empty() {
        // P36: the exact answer format (Gemini takes a type and, optionally, a JSON Schema).
        match &options.response_format {
            Some(crate::chat_stream::ResponseFormat::Json) => {
                gen["responseMimeType"] = json!("application/json");
            }
            Some(crate::chat_stream::ResponseFormat::Schema(s)) => {
                gen["responseMimeType"] = json!("application/json");
                gen["responseJsonSchema"] = s.clone();
            }
            None => {}
        }
    }
    if gen.as_object().is_some_and(|o| !o.is_empty()) {
        body["generationConfig"] = gen;
    }
    body
}

#[async_trait]
impl Provider for Gemini {
    async fn generate_image(
        &self,
        key: &str,
        model: &str,
        prompt: &str,
    ) -> Result<crate::images::GeneratedImage> {
        crate::images::gemini(&self.client, &self.base, key, model, prompt).await
    }

    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        let v = get_json_with(
            &self.client,
            "Google Gemini",
            &format!("{}/models?pageSize=200", self.base),
            &[("x-goog-api-key", key)],
        )
        .await?;
        Ok(v["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|m| {
                        m["supportedGenerationMethods"]
                            .as_array()
                            .is_some_and(|g| g.iter().any(|x| x == "generateContent"))
                    })
                    .filter_map(|m| {
                        let id = m["name"]
                            .as_str()?
                            .trim_start_matches("models/")
                            .to_string();
                        let name = m["displayName"].as_str().unwrap_or(&id).to_string();
                        Some(CloudModel::new(id, name, true))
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
        let model = model.trim_start_matches("models/");
        let req = self
            .client
            .post(format!(
                "{}/models/{model}:streamGenerateContent?alt=sse",
                self.base
            ))
            .header("x-goog-api-key", key)
            .json(&build_body(messages, options));
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(OnyxError::Cancelled),
            r = req.send() => r.map_err(|e| OnyxError::Provider(format!("Couldn't reach Google Gemini: {}", e.without_url())))?,
        };
        let resp = check_status("Google Gemini", resp).await?;
        let mut tokens = None;
        let mut calls: Vec<ToolCall> = Vec::new();
        drive_sse(resp, cancel, |ev| {
            let v: Value = serde_json::from_str(&ev.data).map_err(|_| {
                OnyxError::Provider(
                    "Google Gemini sent something Onyx Studio couldn't read.".into(),
                )
            })?;
            if let Some(msg) = v["error"]["message"].as_str() {
                return Err(OnyxError::Provider(format!(
                    "Google Gemini stopped the answer: {msg}"
                )));
            }
            let mut delta = Delta::default();
            for part in v["candidates"][0]["content"]["parts"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(fc) = part.get("functionCall") {
                    // Gemini gives no call ids, so one is made up.
                    calls.push(ToolCall {
                        id: format!("call-{}", calls.len() + 1),
                        name: fc["name"].as_str().unwrap_or_default().into(),
                        arguments: fc["args"].to_string(),
                        thought_signature: part["thoughtSignature"].as_str().map(String::from),
                    });
                    continue;
                }
                let text = part["text"].as_str().unwrap_or_default();
                if part["thought"].as_bool() == Some(true) {
                    delta.reasoning.push_str(text);
                } else {
                    delta.text.push_str(text);
                }
            }
            if !delta.is_empty() {
                cb(delta);
            }
            let u = &v["usageMetadata"];
            if let Some(c) = u["candidatesTokenCount"].as_u64() {
                tokens = Some(c + u["thoughtsTokenCount"].as_u64().unwrap_or(0));
            }
            Ok(true)
        })
        .await?;
        Ok(StreamOutcome {
            tokens,
            tool_calls: calls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn converts_roles_system_and_inline_data() {
        let msgs = vec![
            WireMessage::text(WireRole::System, "Rules"),
            WireMessage {
                role: WireRole::User,
                parts: vec![
                    WirePart::Text("hi".into()),
                    WirePart::Image {
                        name: "a".into(),
                        mime: "image/png".into(),
                        data: "QQ==".into(),
                    },
                ],
            },
            WireMessage::text(WireRole::Assistant, "hello"),
        ];
        let b = build_body(
            &msgs,
            &ChatOptions {
                reasoning_effort: Some("low".into()),
                temperature: Some(0.3),
                ..Default::default()
            },
        );
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "Rules");
        assert_eq!(
            b["contents"][0]["parts"][1]["inline_data"]["mime_type"],
            "image/png"
        );
        assert_eq!(b["contents"][1]["role"], "model");
        assert_eq!(
            b["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            1024
        );
    }

    #[tokio::test]
    async fn streams_sse_with_thoughts_and_key_in_header() {
        let server = MockServer::start().await;
        let sse = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"thinking\",\"thought\":true}]}}]}\n\n\
data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hi\"}]}}],\"usageMetadata\":{\"candidatesTokenCount\":3}}\n\n";
        Mock::given(method("POST"))
            .and(path("/models/gemini-2.5-pro:streamGenerateContent"))
            .and(header("x-goog-api-key", "k"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse))
            .mount(&server)
            .await;
        Mock::given(method("GET")).and(path("/models")).and(header("x-goog-api-key", "k")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"models":[
            {"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","supportedGenerationMethods":["generateContent"]},
            {"name":"models/embedding-001","supportedGenerationMethods":["embedContent"]}]}))).mount(&server).await;
        let p = Gemini::new(Some(server.uri()));
        let models = p.list_models("k").await.unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gemini-2.5-pro");
        let got = Mutex::new((String::new(), String::new()));
        let out = p
            .stream_chat(
                "k",
                "models/gemini-2.5-pro",
                &[WireMessage::text(WireRole::User, "hi")],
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
        assert_eq!(
            *got.lock().unwrap(),
            ("Hi".to_string(), "thinking".to_string())
        );
        assert_eq!(out.tokens, Some(3));
        let reqs = server.received_requests().await.unwrap();
        assert!(reqs.iter().all(|r| !r.url.as_str().contains("key=")));
    }

    #[test]
    fn p33_tools_use_function_declarations_and_responses() {
        use crate::chat_stream::{ToolCall, ToolSpec};
        let o = ChatOptions { tools: vec![ToolSpec { name: "current_time".into(), description: "d".into(), parameters: json!({"type":"object"}) }], ..Default::default() };
        let msgs = vec![
            WireMessage { role: WireRole::Assistant, parts: vec![WirePart::ToolCall(ToolCall { id: "call-1".into(), name: "current_time".into(), arguments: "{}".into(), thought_signature: None })] },
            WireMessage { role: WireRole::Tool, parts: vec![WirePart::ToolResult { call_id: "call-1".into(), name: "current_time".into(), content: "noon".into() }] },
        ];
        let b = build_body(&msgs, &o);
        assert_eq!(b["tools"][0]["functionDeclarations"][0]["name"], "current_time");
        assert_eq!(b["contents"][0]["parts"][0]["functionCall"]["name"], "current_time");
        assert_eq!(b["contents"][1]["role"], "user");
        assert_eq!(b["contents"][1]["parts"][0]["functionResponse"]["response"]["content"], "noon");
        // Tools off: told as text.
        let b = build_body(&msgs, &ChatOptions::default());
        let sent = b["contents"].to_string();
        assert!(!sent.contains("functionCall") && !sent.contains("functionResponse"), "{sent}");
        assert!(sent.contains("[Used tool current_time:") && sent.contains("[Result of current_time: noon]"));
    }

    #[tokio::test]
    async fn the_thought_signature_is_kept_and_sent_back_with_its_call() {
        let server = MockServer::start().await;
        let sse = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"current_time\",\"args\":{}},\"thoughtSignature\":\"SIG-1\"},{\"functionCall\":{\"name\":\"calculator\",\"args\":{}}}]}}]}\n\n";
        Mock::given(method("POST"))
            .and(path("/models/g:streamGenerateContent"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sse))
            .mount(&server)
            .await;
        let p = Gemini::new(Some(server.uri()));
        let out = p
            .stream_chat("k", "g", &[WireMessage::text(WireRole::User, "hi")], &ChatOptions::default(), &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(out.tool_calls[0].thought_signature.as_deref(), Some("SIG-1"));
        assert_eq!(out.tool_calls[1].thought_signature, None);
        let o = ChatOptions { tools: vec![crate::chat_stream::ToolSpec { name: "current_time".into(), description: "d".into(), parameters: json!({"type":"object"}) }], ..Default::default() };
        let msgs = vec![WireMessage { role: WireRole::Assistant, parts: out.tool_calls.into_iter().map(WirePart::ToolCall).collect() }];
        let b = build_body(&msgs, &o);
        assert_eq!(b["contents"][0]["parts"][0]["thoughtSignature"], "SIG-1");
        assert!(b["contents"][0]["parts"][0]["functionCall"].is_object());
        assert!(b["contents"][0]["parts"][1].get("thoughtSignature").is_none());
    }

    #[test]
    fn older_saved_calls_without_a_signature_still_load() {
        let c: ToolCall = serde_json::from_str(r#"{"id":"a","name":"n","arguments":"{}"}"#).unwrap();
        assert_eq!(c.thought_signature, None);
        assert!(!serde_json::to_string(&c).unwrap().contains("thought"));
    }


    #[test]
    fn p36_gemini_takes_the_json_type_and_schema() {
        use crate::chat_stream::ResponseFormat;
        let o = ChatOptions { response_format: Some(ResponseFormat::Schema(json!({"type":"object"}))), ..Default::default() };
        let b = build_body(&[], &o);
        assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
        assert_eq!(b["generationConfig"]["responseJsonSchema"]["type"], "object");
    }
}
