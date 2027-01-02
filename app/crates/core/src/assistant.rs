use crate::{error::AppError, repository::TaskRepository, service::AppService};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::Url;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../../contracts/generated/")]
pub enum Provider {
    Kimi,
    MiniMax,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../contracts/generated/")]
pub enum AuthMethod {
    #[serde(rename = "oauth")]
    OAuth,
    #[serde(rename = "apiKey")]
    ApiKey,
}

impl Default for AuthMethod {
    fn default() -> Self {
        Self::ApiKey
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct AssistantModel {
    pub id: String,
    pub provider: Provider,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub is_default: bool,
    #[serde(default)]
    pub auth_method: AuthMethod,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct AssistantModelDraft {
    pub id: Option<String>,
    pub provider: Provider,
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub auth_method: AuthMethod,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantModelRecord {
    pub model: AssistantModel,
    pub secret_ref: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct AvailableModel {
    pub id: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct AvailableModelsResult {
    pub models: Vec<AvailableModel>,
    pub default_model_id: Option<String>,
    #[serde(default)]
    pub fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct AvailableModelsRequest {
    pub id: Option<String>,
    pub provider: Provider,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub auth_method: Option<AuthMethod>,
    #[serde(default)]
    #[ts(optional)]
    pub oauth_session_id: Option<String>,
}

#[async_trait::async_trait]
pub trait ProviderCatalog: Send + Sync {
    async fn available_models(
        &self,
        config: &AssistantModel,
        api_key: Option<&str>,
    ) -> Result<AvailableModelsResult, AppError>;

    async fn chat(
        &self,
        _config: &AssistantModel,
        _api_key: Option<&str>,
        _context: crate::chat::ChatContext,
    ) -> Result<crate::chat::ChatResult, AppError> {
        Err(AppError::Network("Chat is not configured".into()))
    }
}

pub trait AssistantRepository: TaskRepository {
    fn list_models(&self) -> Result<Vec<AssistantModel>, AppError>;
    fn get_model_record(&self, id: &str) -> Result<AssistantModelRecord, AppError>;
    fn save_model_record(
        &self,
        record: &AssistantModelRecord,
    ) -> Result<Vec<AssistantModel>, AppError>;
    fn set_default_model(&self, id: &str) -> Result<Vec<AssistantModel>, AppError>;
    fn delete_model(&self, id: &str) -> Result<Vec<AssistantModel>, AppError>;
}

impl<R: AssistantRepository> AppService<R> {
    pub fn list_models(&self) -> Result<Vec<AssistantModel>, AppError> {
        self.repository.list_models()
    }

    pub async fn available_models(
        &self,
        request: AvailableModelsRequest,
    ) -> Result<AvailableModelsResult, AppError> {
        let existing = request
            .id
            .as_deref()
            .map(|id| self.repository.get_model_record(id))
            .transpose()?;
        let mut config = match &existing {
            Some(record) => record.model.clone(),
            None => AssistantModel {
                id: "draft".into(),
                provider: request.provider,
                name: "Draft".into(),
                base_url: request.base_url.clone().unwrap_or_default(),
                model: String::new(),
                is_default: false,
                auth_method: request.auth_method.unwrap_or_default(),
                created_at: Utc::now().to_rfc3339(),
            },
        };
        config.provider = request.provider;
        if let Some(base_url) = request
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            config.base_url = base_url.to_string();
        }
        if let Some(method) = request.auth_method {
            config.auth_method = method;
        }
        validate_provider_url(config.provider, config.auth_method, &config.base_url)?;
        let api_key = self
            .resolve_credential(
                config.provider,
                config.auth_method,
                existing.as_ref(),
                request.api_key.as_deref(),
                request.oauth_session_id.as_deref(),
            )
            .await?;
        self.catalog()?
            .available_models(&config, api_key.as_deref())
            .await
    }

    pub async fn save_model(
        &self,
        draft: AssistantModelDraft,
        api_key: Option<String>,
        oauth_session_id: Option<String>,
    ) -> Result<Vec<AssistantModel>, AppError> {
        let name = draft.name.trim();
        let model_name = draft.model.trim();
        if name.is_empty() || name.len() > 100 || model_name.is_empty() || model_name.len() > 200 {
            return Err(AppError::Validation("Invalid model name or model ID".into()));
        }
        let auth_method = draft.auth_method;
        validate_provider_url(draft.provider, auth_method, &draft.base_url)?;
        if let Some(key) = api_key.as_deref() {
            if key.trim().len() < 10 || key.trim().len() > 500 {
                return Err(AppError::Validation("Invalid API key length".into()));
            }
        }
        let existing = draft
            .id
            .as_deref()
            .map(|id| self.repository.get_model_record(id))
            .transpose()?;
        let is_first = self.repository.list_models()?.is_empty();
        let id = existing
            .as_ref()
            .map(|record| record.model.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let secret_ref = existing
            .as_ref()
            .map(|record| record.secret_ref.clone())
            .filter(|reference| !reference.is_empty())
            .unwrap_or_else(|| format!("assistant-model/{}", Uuid::new_v4()));
        let mut model = AssistantModel {
            id,
            provider: draft.provider,
            name: name.into(),
            base_url: draft.base_url,
            model: model_name.into(),
            is_default: existing
                .as_ref()
                .map(|record| record.model.is_default)
                .unwrap_or(is_first),
            created_at: existing
                .as_ref()
                .map(|record| record.model.created_at.clone())
                .unwrap_or_else(|| Utc::now().to_rfc3339()),
            auth_method,
        };

        if auth_method == AuthMethod::ApiKey {
            let missing = match draft.provider {
                Provider::MiniMax => "MiniMax API key is required",
                Provider::Kimi => "Kimi API key is required",
            };
            let key = self
                .resolve_credential(
                    draft.provider,
                    auth_method,
                    existing.as_ref(),
                    api_key.as_deref(),
                    None,
                )
                .await?
                .ok_or_else(|| AppError::SecretStore(missing.to_string()))?;
            self.check_model_available(&model, &key, model.provider == Provider::MiniMax)
                .await?;
            self.secrets()?.set(&secret_ref, &key)?;
        } else {
            let token = self
                .resolve_oauth_token(draft.provider, oauth_session_id.as_deref(), existing.as_ref())
                .await?;
            if draft.provider == Provider::MiniMax {
                let trimmed_default = model.base_url.trim().trim_end_matches('/');
                let is_default_endpoint = matches!(
                    trimmed_default,
                    "https://api.minimaxi.com/anthropic" | "https://api.minimax.io/anthropic"
                );
                if is_default_endpoint {
                    if let Some(resource_url) = token
                        .resource_url
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        model.base_url = resource_url.trim_end_matches('/').to_string();
                    }
                }
            }
            self.check_model_available(&model, &token.access_token, false)
                .await?;
            let encoded =
                serde_json::to_string(&token).map_err(|e| AppError::SecretStore(e.to_string()))?;
            self.secrets()?.set(&secret_ref, &encoded)?;
            if let Some(sid) = oauth_session_id.as_deref() {
                self.lock_oauth_sessions()?.remove(sid);
            }
        }
        self.repository
            .save_model_record(&AssistantModelRecord { model, secret_ref })
    }

    async fn check_model_available(
        &self,
        model: &AssistantModel,
        key: &str,
        strict: bool,
    ) -> Result<(), AppError> {
        let result = self.catalog()?.available_models(model, Some(key)).await;
        let list = match result {
            Ok(list) => list,
            Err(err) if strict => return Err(err),
            Err(_) => return Ok(()),
        };
        if strict {
            if !list.models.iter().any(|item| item.id == model.model) {
                return Err(AppError::Validation("Selected model is not available".into()));
            }
        } else if !list.fallback
            && !list.models.is_empty()
            && !list.models.iter().any(|item| item.id == model.model)
        {
            return Err(AppError::Validation("Selected model is not available".into()));
        }
        Ok(())
    }

    pub fn set_default_model(&self, id: &str) -> Result<Vec<AssistantModel>, AppError> {
        self.repository.set_default_model(id)
    }

    pub fn delete_model(&self, id: &str) -> Result<Vec<AssistantModel>, AppError> {
        let record = self.repository.get_model_record(id)?;
        let models = self.repository.delete_model(id)?;
        if !record.secret_ref.is_empty() {
            self.secrets()?.delete(&record.secret_ref)?;
        }
        Ok(models)
    }

    pub(crate) async fn resolve_credential(
        &self,
        provider: Provider,
        auth_method: AuthMethod,
        existing: Option<&AssistantModelRecord>,
        supplied_key: Option<&str>,
        oauth_session_id: Option<&str>,
    ) -> Result<Option<String>, AppError> {
        if auth_method == AuthMethod::OAuth {
            return self
                .resolve_oauth_token(provider, oauth_session_id, existing)
                .await
                .map(|token| Some(token.access_token));
        }
        if let Some(key) = supplied_key.map(str::trim).filter(|value| !value.is_empty()) {
            return Ok(Some(key.to_string()));
        }
        if let Some(record) = existing {
            let secret_is_api_key = record.model.auth_method == AuthMethod::ApiKey;
            if !record.secret_ref.is_empty() && secret_is_api_key {
                return self.secrets()?.get(&record.secret_ref).map(Some).map_err(|_| {
                    AppError::SecretStore(
                        "Saved API key is missing from system keychain; please re-enter API key".into(),
                    )
                });
            }
        }
        Ok(None)
    }

    pub(crate) fn secrets(&self) -> Result<&dyn crate::secrets::SecretStore, AppError> {
        self.secrets
            .as_deref()
            .ok_or_else(|| AppError::SecretStore("Secret store is not configured".into()))
    }

    pub(crate) fn catalog(&self) -> Result<&dyn ProviderCatalog, AppError> {
        self.catalog
            .as_deref()
            .ok_or_else(|| AppError::Network("AI provider is not configured".into()))
    }
}

fn validate_provider_url(
    provider: Provider,
    auth_method: AuthMethod,
    value: &str,
) -> Result<(), AppError> {
    let url = Url::parse(value).map_err(|_| AppError::Validation("Invalid provider URL".into()))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation(
            "Provider URL must not contain credentials".into(),
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| AppError::Validation("Provider URL has no host".into()))?;
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    let https_ok = url.scheme() == "https";
    let loopback_ok = cfg!(debug_assertions) && url.scheme() == "http" && loopback;
    if !https_ok && !loopback_ok {
        return Err(AppError::Validation(
            "Provider URL scheme is not allowed".into(),
        ));
    }
    if provider == Provider::MiniMax && auth_method == AuthMethod::ApiKey {
        if matches!(
            host,
            "api.minimax.cn" | "api.minimax.io" | "api.minimaxi.com"
        ) {
            return Ok(());
        }
        return Err(AppError::Validation(
            "MiniMax provider host is not allowed".into(),
        ));
    }
    Ok(())
}
