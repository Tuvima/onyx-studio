//! OpenRouter (OpenAI format at https://openrouter.ai/api/v1).

use super::openai::{build_body, get_json, stream_openai_format, Flavor};
use super::{guess_reads_images, http_client, CloudModel, Provider};
use crate::chat_stream::{ChatOptions, DeltaFn, StreamOutcome, WireMessage};
use crate::error::Result;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

const DEFAULT_BASE: &str = "https://openrouter.ai/api/v1";

pub struct OpenRouter {
    base: String,
    client: reqwest::Client,
}

impl OpenRouter {
    pub fn new(base: Option<String>) -> Self {
        OpenRouter {
            base: base.unwrap_or_else(|| DEFAULT_BASE.into()),
            client: http_client(),
        }
    }
}

#[async_trait]
impl Provider for OpenRouter {
    async fn generate_image(
        &self,
        key: &str,
        model: &str,
        prompt: &str,
    ) -> Result<crate::images::GeneratedImage> {
        crate::images::openrouter(&self.client, &self.base, key, model, prompt).await
    }

    async fn image_price(&self, key: &str, model: &str) -> Option<f64> {
        crate::images::openrouter_price(&self.client, &self.base, key, model).await
    }

    async fn list_models(&self, key: &str) -> Result<Vec<CloudModel>> {
        // The model list is public, so the key is checked on its own first.
        get_json(
            &self.client,
            "OpenRouter",
            &format!("{}/key", self.base),
            Some(key),
        )
        .await?;
        let v = get_json(
            &self.client,
            "OpenRouter",
            &format!("{}/models", self.base),
            Some(key),
        )
        .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        let id = m["id"].as_str()?;
                        let sees = match m["architecture"]["input_modalities"].as_array() {
                            Some(mods) => mods.iter().any(|x| x.as_str() == Some("image")),
                            None => guess_reads_images(id),
                        };
                        Some(CloudModel::new(id, m["name"].as_str().unwrap_or(id), sees))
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
        let body = build_body(
            model,
            messages,
            options,
            Flavor {
                usage: true,
                reasoning_effort: false,
                nested_reasoning: true,
            },
        );
        stream_openai_format(
            &self.client,
            "OpenRouter",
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
    async fn checks_key_lists_models_and_streams_with_nested_reasoning() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":{}})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":[
            {"id":"a/vision","name":"Vision","architecture":{"input_modalities":["text","image"]}},
            {"id":"b/text","name":"Text","architecture":{"input_modalities":["text"]}}]})))
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_string("data: {\"choices\":[{\"delta\":{\"content\":\"yo\",\"reasoning\":\"th\"}}]}\n\ndata: [DONE]\n\n"))
            .mount(&server).await;
        let p = OpenRouter::new(Some(server.uri()));
        let models = p.list_models("k").await.unwrap();
        assert_eq!(
            (models[0].reads_images, models[1].reads_images),
            (true, false)
        );
        let got = Mutex::new((String::new(), String::new()));
        let o = ChatOptions {
            reasoning_effort: Some("low".into()),
            temperature: None,
            ..Default::default()
        };
        p.stream_chat(
            "k",
            "a/vision",
            &[WireMessage::text(WireRole::User, "hi")],
            &o,
            &|d| {
                let mut g = got.lock().unwrap();
                g.0 += &d.text;
                g.1 += &d.reasoning;
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(*got.lock().unwrap(), ("yo".to_string(), "th".to_string()));
        let reqs = server.received_requests().await.unwrap();
        let sent: Value = serde_json::from_slice(
            &reqs
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .unwrap()
                .body,
        )
        .unwrap();
        assert_eq!(sent["reasoning"]["effort"], "low");
    }
}
