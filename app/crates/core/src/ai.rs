use crate::{
    assistant::{
        AssistantModel, AuthMethod, AvailableModel, AvailableModelsResult, Provider,
        ProviderCatalog,
    },
    chat::{ChatContext, ChatResult},
    error::AppError,
};
use serde_json::{json, Value};
use std::time::Duration;

pub struct ReqwestAiTransport {
    client: reqwest::Client,
}

impl ReqwestAiTransport {
    pub fn new() -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(90))
            .build()
            .map_err(|e| AppError::Network(e.to_string()))?;
        Ok(Self { client })
    }
}

fn is_minimax_oauth(config: &AssistantModel) -> bool {
    config.provider == Provider::MiniMax && config.auth_method == AuthMethod::OAuth
}

fn uses_fallback_models(config: &AssistantModel) -> bool {
    config.provider == Provider::Kimi || is_minimax_oauth(config)
}

#[async_trait::async_trait]
impl ProviderCatalog for ReqwestAiTransport {
    async fn available_models(
        &self,
        config: &AssistantModel,
        api_key: Option<&str>,
    ) -> Result<AvailableModelsResult, AppError> {
        let (base_url, key) = effective_credentials(config, api_key)?;
        let minimax_oauth = is_minimax_oauth(config);
        let mut request = if minimax_oauth {
            self.client
                .get(endpoint(&minimax_anthropic_api_root(&base_url), "models"))
                .header("anthropic-version", "2023-06-01")
        } else {
            self.client.get(endpoint(&base_url, "models"))
        };
        request = request.bearer_auth(key.unwrap_or_default());
        let fallback = || match config.provider {
            Provider::Kimi => fallback_models_result(),
            Provider::MiniMax => minimax_fallback_models_result(),
        };
        let sent = request.send().await;
        let response = match sent {
            Ok(response) => response,
            Err(err) => {
                if uses_fallback_models(config) {
                    return Ok(fallback());
                }
                return Err(network_error(err));
            }
        };
        if !response.status().is_success() {
            if uses_fallback_models(config) {
                return Ok(fallback());
            }
            return Err(http_error("Model listing", response).await);
        }
        let payload: Value = match response.json().await {
            Ok(value) => value,
            Err(err) => {
                if uses_fallback_models(config) {
                    return Ok(fallback());
                }
                return Err(network_error(err));
            }
        };
        let Some(models) = parse_models_entries(&payload) else {
            if uses_fallback_models(config) {
                return Ok(fallback());
            }
            return Err(AppError::Network(
                "Provider returned an invalid model list".into(),
            ));
        };
        if models.is_empty() && uses_fallback_models(config) {
            return Ok(fallback());
        }
        let default_model_id = payload
            .get("defaultModelId")
            .or_else(|| payload.get("default_model_id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| models.first().map(|model| model.id.clone()));
        Ok(AvailableModelsResult {
            models,
            default_model_id,
            fallback: false,
        })
    }

    async fn chat(
        &self,
        config: &AssistantModel,
        api_key: Option<&str>,
        context: ChatContext,
    ) -> Result<ChatResult, AppError> {
        let (base_url, key) = effective_credentials(config, api_key)?;
        if is_minimax_oauth(config) {
            let system = system_prompt(&context)?;
            let raw_messages: Vec<Value> = context
                .messages
                .iter()
                .map(|message| json!({"role": message.role, "content": message.content}))
                .collect();
            let body = anthropic_request_body(config, &system, &raw_messages);
            let response = self
                .client
                .post(endpoint(&minimax_anthropic_api_root(&base_url), "messages"))
                .bearer_auth(key.unwrap_or_default())
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .map_err(network_error)?;
            if !response.status().is_success() {
                return Err(http_error("MiniMax Anthropic chat", response).await);
            }
            let payload: Value = response.json().await.map_err(network_error)?;
            let text = parse_anthropic_text(&payload)?;
            return parse_chat_content(&text);
        }

        let mut messages = vec![json!({"role":"system","content":system_prompt(&context)?})];
        messages.extend(
            context
                .messages
                .iter()
                .map(|message| json!({"role":message.role,"content":message.content})),
        );
        let response = self
            .client
            .post(endpoint(&base_url, "chat/completions"))
            .bearer_auth(key.unwrap_or_default())
            .json(&chat_request_body(config, &messages))
            .send()
            .await
            .map_err(network_error)?;
        if !response.status().is_success() {
            return Err(http_error("Chat", response).await);
        }
        let payload: Value = response.json().await.map_err(network_error)?;
        let content = payload
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::Network("Provider returned no chat content".into()))?;
        parse_chat_content(content)
    }
}

fn effective_credentials(
    config: &AssistantModel,
    api_key: Option<&str>,
) -> Result<(String, Option<String>), AppError> {
    let base_url = config.base_url.trim();
    if base_url.is_empty() {
        return Err(AppError::Validation("Provider base URL is required".into()));
    }
    let key = api_key
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if key.is_none() {
        let message = match config.provider {
            Provider::Kimi => {
                "Kimi credential is required; sign in with Kimi or provide an API key"
            }
            Provider::MiniMax => {
                if config.auth_method == AuthMethod::OAuth {
                    "MiniMax sign-in has expired or is missing; please sign in with MiniMax again"
                } else {
                    "MiniMax API key is required"
                }
            }
        };
        return Err(AppError::SecretStore(message.into()));
    }
    Ok((base_url.to_string(), key))
}

fn chat_request_body(config: &AssistantModel, messages: &[Value]) -> Value {
    match config.provider {
        Provider::Kimi => json!({
            "model": config.model,
            "messages": messages,
            "max_tokens": 8192
        }),
        Provider::MiniMax => json!({
            "model": config.model,
            "messages": messages,
            "max_tokens": 1800,
            "response_format": { "type": "json_object" }
        }),
    }
}

pub fn minimax_anthropic_api_root(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/v1") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    }
}

pub fn anthropic_request_body(
    config: &AssistantModel,
    system: &str,
    messages: &[Value],
) -> serde_json::Value {
    let filtered: Vec<Value> = messages
        .iter()
        .filter(|m| {
            let role = m.get("role").and_then(Value::as_str).unwrap_or("");
            role == "user" || role == "assistant"
        })
        .map(|m| {
            json!({
                "role": m.get("role").and_then(Value::as_str).unwrap_or("user"),
                "content": m.get("content").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    json!({
        "model": config.model,
        "max_tokens": 8192,
        "system": system,
        "messages": filtered
    })
}

pub fn parse_anthropic_text(payload: &Value) -> Result<String, AppError> {
    let mut parts = Vec::new();
    if let Some(blocks) = payload.get("content").and_then(Value::as_array) {
        for item in blocks {
            let is_text = item.get("type").and_then(Value::as_str) == Some("text");
            if !is_text {
                continue;
            }
            if let Some(text) = item.get("text").and_then(Value::as_str) {
                if !text.trim().is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        return Err(AppError::Network(
            "MiniMax Anthropic response contained no text content".into(),
        ));
    }
    Ok(parts.join("\n"))
}

fn endpoint(base_url: &str, path: &str) -> String {
    format!("{}/{}", base_url.trim_end_matches('/'), path)
}

async fn http_error(context: &str, response: reqwest::Response) -> AppError {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let snippet: String = body.chars().take(300).collect();
    AppError::Network(format!("{context} failed with HTTP {status}: {snippet}"))
}

fn parse_models_entries(payload: &Value) -> Option<Vec<AvailableModel>> {
    let entries = payload
        .get("data")
        .or_else(|| payload.get("models"))
        .and_then(Value::as_array)?;
    Some(
        entries
            .iter()
            .filter_map(|entry| {
                entry
                    .get("id")
                    .or_else(|| entry.get("model"))
                    .and_then(Value::as_str)
                    .map(|id| AvailableModel {
                        id: id.into(),
                        display_name: entry
                            .get("displayName")
                            .or_else(|| entry.get("display_name"))
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    })
            })
            .collect(),
    )
}

fn minimax_fallback_models_result() -> AvailableModelsResult {
    AvailableModelsResult {
        models: vec![
            AvailableModel {
                id: "MiniMax-M4".into(),
                display_name: Some("MiniMax M4".into()),
            },
            AvailableModel {
                id: "MiniMax-M3".into(),
                display_name: Some("MiniMax M3".into()),
            },
            AvailableModel {
                id: "MiniMax-M3.1-Flash".into(),
                display_name: Some("MiniMax M3.1 Flash".into()),
            },
            AvailableModel {
                id: "MiniMax-M3.1-Flash-Preview".into(),
                display_name: Some("MiniMax M3.1 Flash Preview".into()),
            },
        ],
        default_model_id: Some("MiniMax-M3".into()),
        fallback: true,
    }
}

fn fallback_models_result() -> AvailableModelsResult {
    AvailableModelsResult {
        models: vec![
            AvailableModel {
                id: "k3.2-flash".into(),
                display_name: Some("K3.2 Flash".into()),
            },
            AvailableModel {
                id: "k3.1-pro".into(),
                display_name: Some("K3.1 Pro".into()),
            },
            AvailableModel {
                id: "k3.1-pro-highspeed".into(),
                display_name: Some("K3.1 Pro Highspeed".into()),
            },
            AvailableModel {
                id: "k3".into(),
                display_name: Some("K3".into()),
            },
            AvailableModel {
                id: "k3-256k".into(),
                display_name: Some("K3 256K".into()),
            },
            AvailableModel {
                id: "kimi-for-coding".into(),
                display_name: Some("Kimi for Coding".into()),
            },
            AvailableModel {
                id: "kimi-for-coding-highspeed".into(),
                display_name: Some("Kimi for Coding Highspeed".into()),
            },
        ],
        default_model_id: Some("k3.2-flash".into()),
        fallback: true,
    }
}

fn system_prompt(context: &ChatContext) -> Result<String, AppError> {
    let tasks =
        serde_json::to_string(&context.tasks).map_err(|e| AppError::Validation(e.to_string()))?;
    Ok(format!(
        "You manage only workspace {}. Current tasks: {}. Return JSON with text and actions. actions is an array of {{action,payload,summary}}. Supported actions: create_task, update_task_status, add_progress_log, move_task_to_recycle_bin, reorder_tasks. Every payload must include workspaceId. Never execute writes without a proposal.",
        context.workspace_id, tasks
    ))
}

fn strip_code_fence(text: &str) -> &str {
    if text.starts_with("```") && text.ends_with("```") && text.len() >= 6 {
        let inner = &text[3..text.len() - 3];
        let inner = inner.strip_prefix("json").unwrap_or(inner);
        return inner.trim();
    }
    text
}

fn parse_chat_content(content: &str) -> Result<ChatResult, AppError> {
    let trimmed = strip_code_fence(content.trim());
    let parsed = serde_json::from_str::<Value>(trimmed).ok().or_else(|| {
        let start = trimmed.find('{')?;
        let end = trimmed.rfind('}')?;
        if end <= start {
            return None;
        }
        serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
    });
    if let Some(value) = parsed.filter(|v| v.get("text").and_then(Value::as_str).is_some()) {
        let text = value_str(&value);
        let raw_actions = value.get("actions").cloned().unwrap_or_else(|| json!([]));
        let actions = serde_json::from_value(raw_actions)
            .map_err(|_| AppError::Network("Provider returned invalid actions".into()))?;
        return Ok(ChatResult { text, actions });
    }
    if trimmed.is_empty() {
        return Err(AppError::Network("Provider returned empty content".into()));
    }
    Ok(ChatResult {
        text: content.to_string(),
        actions: Vec::new(),
    })
}

fn value_str(value: &Value) -> String {
    value
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn network_error(error: reqwest::Error) -> AppError {
    AppError::Network(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_config(provider: Provider, base_url: &str) -> AssistantModel {
        AssistantModel {
            id: "m1".into(),
            provider,
            name: "Test".into(),
            base_url: base_url.to_string(),
            model: "kimi-for-coding".into(),
            is_default: true,
            created_at: "2027-01-02T00:00:00Z".into(),
            auth_method: AuthMethod::ApiKey,
        }
    }

    #[test]
    fn kimi_credentials_use_config_base_url_and_key() {
        let cfg = make_config(Provider::Kimi, "https://api.kimi.com/coding/v1");
        let (base, key) = effective_credentials(&cfg, Some("token-123")).unwrap();
        assert_eq!(base, "https://api.kimi.com/coding/v1");
        assert_eq!(key.as_deref(), Some("token-123"));

        let err = effective_credentials(&cfg, None).unwrap_err().to_string();
        assert!(!err.contains("KIMI_AGENTGW"));
        assert!(err.contains("Kimi"));
    }

    #[test]
    fn parses_provider_text_and_actions() {
        let json_text = r#"{"text":"Done","actions":[{"action":"create_task","payload":{"workspaceId":"admin"},"summary":"Create"}]}"#;
        let result = parse_chat_content(json_text).unwrap();
        assert_eq!(result.text, "Done");
        assert_eq!(result.actions.len(), 1);
    }

    #[test]
    fn plain_text_has_no_actions() {
        let result = parse_chat_content("Hello").unwrap();
        assert_eq!(result.text, "Hello");
        assert!(result.actions.is_empty());
    }

    #[test]
    fn parses_fenced_and_wrapped_json() {
        let fenced = "```json\n{\"text\":\"Fenced\",\"actions\":[]}\n```";
        assert_eq!(parse_chat_content(fenced).unwrap().text, "Fenced");

        let wrapped = "Result below:\n{\"text\":\"Wrapped\",\"actions\":[]}\nDone";
        assert_eq!(parse_chat_content(wrapped).unwrap().text, "Wrapped");

        let plain = parse_chat_content("just text").unwrap();
        assert_eq!(plain.text, "just text");
        assert!(parse_chat_content("   ").is_err());
    }

    #[test]
    fn chat_body_adapts_by_provider() {
        let messages = vec![json!({"role": "user", "content": "hi"})];
        let kimi = chat_request_body(&make_config(Provider::Kimi, "https://a"), &messages);
        assert!(kimi.get("response_format").is_none());
        assert_eq!(kimi["max_tokens"], 8192);

        let mm = chat_request_body(&make_config(Provider::MiniMax, "https://b"), &messages);
        assert_eq!(mm["max_tokens"], 1800);
        assert_eq!(mm["response_format"]["type"], "json_object");
    }

    #[test]
    fn parses_models_entries_and_builds_fallback() {
        let parsed = parse_models_entries(&json!({"data": [{"id": "k3"}]})).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "k3");
        assert!(parse_models_entries(&json!({})).is_none());

        let fallback = fallback_models_result();
        assert!(fallback.fallback);
        assert_eq!(fallback.default_model_id.as_deref(), Some("k3.2-flash"));
        assert!(fallback.models.iter().any(|m| m.id == "k3.2-flash"));
        assert!(fallback.models.iter().any(|m| m.id == "k3.1-pro"));
    }

    #[test]
    fn minimax_anthropic_root_normalizes_v1_suffix() {
        assert_eq!(
            minimax_anthropic_api_root("https://api.minimaxi.com/anthropic"),
            "https://api.minimaxi.com/anthropic/v1"
        );
        assert_eq!(
            minimax_anthropic_api_root("https://api.minimaxi.com/anthropic/"),
            "https://api.minimaxi.com/anthropic/v1"
        );
        assert_eq!(
            minimax_anthropic_api_root("https://api.minimaxi.com/anthropic/v1"),
            "https://api.minimaxi.com/anthropic/v1"
        );
    }

    #[test]
    fn anthropic_body_extracts_system_and_filters_roles() {
        let mut cfg = make_config(Provider::MiniMax, "https://api.minimaxi.com/anthropic");
        cfg.model = "MiniMax-M3".into();
        cfg.auth_method = AuthMethod::OAuth;
        let messages = vec![
            json!({"role": "system", "content": "sys inline"}),
            json!({"role": "user", "content": "hi"}),
            json!({"role": "assistant", "content": "hello"}),
        ];
        let body = anthropic_request_body(&cfg, "TOP SYSTEM", &messages);
        assert_eq!(body["system"], "TOP SYSTEM");
        assert_eq!(body["model"], "MiniMax-M3");
        assert_eq!(body["max_tokens"], 8192);
        assert!(body.get("response_format").is_none());
        assert!(body.get("temperature").is_none());
        let arr = body["messages"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["role"], "user");
        assert_eq!(arr[1]["role"], "assistant");
    }

    #[test]
    fn anthropic_text_parses_blocks_and_models_fallback() {
        let payload = json!({
            "content": [
                {"type": "thinking", "thinking": "internal"},
                {"type": "text", "text": "{\"text\":\"OK\","},
                {"type": "text", "text": "\"actions\":[]}"}
            ]
        });
        let text = parse_anthropic_text(&payload).unwrap();
        assert_eq!(parse_chat_content(&text).unwrap().text, "OK");
        let empty = json!({"content": [{"type": "thinking", "thinking": "x"}]});
        assert!(parse_anthropic_text(&empty).is_err());

        let mm_fallback = minimax_fallback_models_result();
        assert!(mm_fallback.fallback);
        assert_eq!(mm_fallback.default_model_id.as_deref(), Some("MiniMax-M3"));
        assert!(mm_fallback.models.iter().any(|m| m.id == "MiniMax-M4"));

        let model_key_entries =
            parse_models_entries(&json!({"data": [{"model": "MiniMax-M3"}]})).unwrap();
        assert_eq!(model_key_entries[0].id, "MiniMax-M3");
    }
}
