//! Any server that speaks the OpenAI format at an address the user gives (LM Studio, vLLM, a company gateway...).

use super::openai::{build_body, get_json, stream_openai_format, Flavor};
use super::{guess_reads_images, http_client, CloudModel, Provider};
use crate::chat_stream::{ChatOptions, DeltaFn, StreamOutcome, WireMessage};
use crate::error::Result;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

/// A compatible server at the user's address (for example `http://localhost:1234/v1`).
pub struct Compat {
    base: String,
    client: reqwest::Client,
}

impl Compat {
    pub fn new(base: String) -> Self {
        Compat {
            base,
            client: http_client(),
        }
    }
}

#[async_trait]
impl Provider for Compat {
    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        let v = get_json(
            &self.client,
            "The server",
            &format!("{}/models", self.base),
            Some(key),
        )
        .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m["id"].as_str())
                    .map(|id| CloudModel::new(id, id, guess_reads_images(id)))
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
        // Many compatible servers reject unknown fields, so only the basics are sent.
        let body = build_body(
            model,
            messages,
            options,
            Flavor {
                usage: false,
                reasoning_effort: false,
                nested_reasoning: false,
            },
        );
        stream_openai_format(
            &self.client,
            "The server",
            &format!("{}/chat/completions", self.base),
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
    use crate::chat_stream::WireRole;
    use serde_json::{json, Value};
    use std::sync::Mutex;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn streams_from_the_users_address_without_extras() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n",
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"data":[{"id":"my-model"}]})),
            )
            .mount(&server)
            .await;
        let p = Compat::new(format!("{}/v1", server.uri()));
        assert_eq!(p.list_models("").await.unwrap()[0].id, "my-model");
        let got = Mutex::new(String::new());
        let opts = ChatOptions {
            reasoning_effort: Some("high".into()),
            temperature: None,
            ..Default::default()
        };
        p.stream_chat(
            "",
            "my-model",
            &[WireMessage::text(WireRole::User, "hi")],
            &opts,
            &|d| got.lock().unwrap().push_str(&d.text),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(*got.lock().unwrap(), "ok");
        let reqs = server.received_requests().await.unwrap();
        let sent: Value = serde_json::from_slice(
            &reqs
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .unwrap()
                .body,
        )
        .unwrap();
        assert!(sent.get("stream_options").is_none() && sent.get("reasoning_effort").is_none());
    }
}
