#![allow(dead_code)]

use kempt_core::{
    assistant::{
        AssistantModel, AssistantModelDraft, AuthMethod, AvailableModel, AvailableModelsResult,
        Provider, ProviderCatalog,
    },
    chat::{AssistantAction, AssistantActionDraft, ChatContext, ChatRequest, ChatResult},
    error::AppError,
    oauth::{DeviceTokenPoll, FlowGrant, OAuthClient, OAuthTokens, StartedFlow},
    secrets::MemorySecretStore,
    service::AppService,
};
use kempt_storage::SqliteRepository;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub struct AssistantFixture {
    pub _dir: tempfile::TempDir,
    pub db_path: std::path::PathBuf,
    pub service: AppService<SqliteRepository>,
    pub secrets: Arc<MemorySecretStore>,
    pub provider: Arc<MockProviderCatalog>,
    pub oauth: Arc<MockOAuthClient>,
    pub minimax_oauth: Arc<MockOAuthClient>,
}

impl AssistantFixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("assistant.db");
        let db = kempt_storage::Database::open(&db_path).unwrap();
        db.migrate().unwrap();
        let secrets = Arc::new(MemorySecretStore::default());
        let provider = Arc::new(MockProviderCatalog::default());
        provider.set_model_ids(&["MiniMax-Text-01"]);
        let oauth = Arc::new(MockOAuthClient::new(Provider::Kimi));
        let minimax_oauth = Arc::new(MockOAuthClient::new(Provider::MiniMax));
        let service = AppService::with_assistant(
            SqliteRepository::new(db),
            secrets.clone(),
            provider.clone(),
        )
        .with_kimi_oauth_client(oauth.clone())
        .with_minimax_oauth_client(minimax_oauth.clone());
        Self {
            _dir: dir,
            db_path,
            service,
            secrets,
            provider,
            oauth,
            minimax_oauth,
        }
    }

    pub async fn insert_action(&self, action: &str) -> AssistantAction {
        self.service
            .save_model(sample_model(), Some("secret-value".into()), None)
            .await
            .unwrap();
        self.provider.push_chat(ChatResult {
            text: "Proposal".into(),
            actions: vec![AssistantActionDraft {
                action: action.into(),
                payload: serde_json::json!({"workspaceId":"admin","title":"Created","dueDate":"2026-01-02"}),
                summary: "Create a task".into(),
            }],
        });
        let res = self.service
            .chat(ChatRequest {
                workspace_id: "admin".into(),
                model_id: None,
                session_id: None,
                message: "Create".into(),
            })
            .await
            .unwrap();
        self.service
            .list_actions("admin", Some(&res.session.id))
            .unwrap()
            .remove(0)
    }
}

pub fn sample_model() -> AssistantModelDraft {
    AssistantModelDraft {
        id: None,
        provider: Provider::MiniMax,
        name: "MiniMax".into(),
        base_url: "https://api.minimax.io".into(),
        model: "MiniMax-Text-01".into(),
        auth_method: AuthMethod::ApiKey,
    }
}

pub fn kimi_draft(auth_method: AuthMethod, base_url: &str, model: &str) -> AssistantModelDraft {
    AssistantModelDraft {
        id: None,
        provider: Provider::Kimi,
        name: "Kimi".into(),
        base_url: base_url.into(),
        model: model.into(),
        auth_method,
    }
}

pub fn minimax_draft(auth_method: AuthMethod, base_url: &str, model: &str) -> AssistantModelDraft {
    AssistantModelDraft {
        id: None,
        provider: Provider::MiniMax,
        name: "MiniMax".into(),
        base_url: base_url.into(),
        model: model.into(),
        auth_method,
    }
}

pub fn sample_tokens(access: &str, refresh: &str, expires_in: i64) -> OAuthTokens {
    OAuthTokens {
        access_token: access.to_string(),
        refresh_token: Some(refresh.to_string()),
        expires_in,
        token_type: "Bearer".to_string(),
        resource_url: None,
    }
}

pub struct MockOAuthClient {
    provider: Provider,
    polls: Mutex<VecDeque<Result<DeviceTokenPoll, AppError>>>,
    refreshes: Mutex<VecDeque<Result<OAuthTokens, AppError>>>,
    refresh_calls: Mutex<Vec<String>>,
}

impl MockOAuthClient {
    pub fn new(provider: Provider) -> Self {
        Self {
            provider,
            polls: Mutex::new(VecDeque::new()),
            refreshes: Mutex::new(VecDeque::new()),
            refresh_calls: Mutex::new(Vec::new()),
        }
    }

    pub fn push_poll(&self, outcome: DeviceTokenPoll) {
        self.polls.lock().unwrap().push_back(Ok(outcome));
    }

    pub fn push_refresh(&self, tokens: OAuthTokens) {
        self.refreshes.lock().unwrap().push_back(Ok(tokens));
    }

    pub fn push_refresh_error(&self, error: AppError) {
        self.refreshes.lock().unwrap().push_back(Err(error));
    }

    pub fn refresh_count(&self) -> usize {
        self.refresh_calls.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl OAuthClient for MockOAuthClient {
    async fn start_flow(
        &self,
        _oauth_host: &str,
        _client_id: &str,
    ) -> Result<StartedFlow, AppError> {
        let flow = match self.provider {
            Provider::Kimi => StartedFlow {
                grant: FlowGrant::Kimi {
                    device_code: "device-secret-001".into(),
                },
                user_code: "KIMI-1234".into(),
                verification_uri: "https://www.kimi.com/code/authorize_device?code=KIMI-1234"
                    .into(),
                expires_at_ms: 4_000_000_000_000,
                interval_secs: 5,
            },
            Provider::MiniMax => StartedFlow {
                grant: FlowGrant::MiniMax {
                    user_code: "MM12-3456".into(),
                    code_verifier: "minimax-code-verifier-super-secret-0123456789abcdef".into(),
                },
                user_code: "MM12-3456".into(),
                verification_uri:
                    "https://platform.minimaxi.com/oauth-authorize?user_code=MM12-3456".into(),
                expires_at_ms: 4_000_000_000_000,
                interval_secs: 3,
            },
        };
        Ok(flow)
    }

    async fn poll_flow(
        &self,
        _oauth_host: &str,
        _client_id: &str,
        _grant: &FlowGrant,
    ) -> Result<DeviceTokenPoll, AppError> {
        self.polls
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(AppError::Network("Unexpected extra poll".into())))
    }

    async fn refresh_token(
        &self,
        _oauth_host: &str,
        _client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError> {
        self.refresh_calls
            .lock()
            .unwrap()
            .push(refresh_token.to_string());
        self.refreshes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(AppError::Network("Unexpected refresh call".into())))
    }
}

#[derive(Default)]
pub struct MockProviderCatalog {
    chats: Mutex<Vec<ChatResult>>,
    model_ids: Mutex<Vec<String>>,
    fail_models: Mutex<bool>,
    calls: Mutex<Vec<(String, Option<String>)>>,
    context_history: Mutex<Vec<Vec<String>>>,
}

impl MockProviderCatalog {
    pub fn last_context_texts(&self) -> Vec<String> {
        self.context_history
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }

    pub fn push_chat(&self, result: ChatResult) {
        self.chats.lock().unwrap().push(result);
    }

    pub fn set_model_ids(&self, ids: &[&str]) {
        *self.model_ids.lock().unwrap() = ids.iter().map(|id| id.to_string()).collect();
    }

    pub fn set_fail_models(&self, fail: bool) {
        *self.fail_models.lock().unwrap() = fail;
    }

    pub fn model_calls(&self) -> Vec<(String, Option<String>)> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ProviderCatalog for MockProviderCatalog {
    async fn available_models(
        &self,
        config: &AssistantModel,
        api_key: Option<&str>,
    ) -> Result<AvailableModelsResult, AppError> {
        self.calls
            .lock()
            .unwrap()
            .push((config.base_url.clone(), api_key.map(str::to_string)));
        if *self.fail_models.lock().unwrap() {
            return Err(AppError::Network("Mock models failure".into()));
        }
        let ids = self.model_ids.lock().unwrap();
        let models: Vec<AvailableModel> = ids
            .iter()
            .map(|id| AvailableModel {
                id: id.clone(),
                display_name: None,
            })
            .collect();
        Ok(AvailableModelsResult {
            default_model_id: models.first().map(|m| m.id.clone()),
            models,
            fallback: false,
        })
    }

    async fn chat(
        &self,
        _config: &AssistantModel,
        api_key: Option<&str>,
        context: ChatContext,
    ) -> Result<ChatResult, AppError> {
        if api_key.map(str::is_empty).unwrap_or(true) {
            return Err(AppError::SecretStore(
                "Mock provider credential is required".into(),
            ));
        }
        self.context_history.lock().unwrap().push(
            context.messages.iter().map(|m| m.content.clone()).collect(),
        );
        self.chats
            .lock()
            .unwrap()
            .pop()
            .ok_or_else(|| AppError::Network("Mock provider failure".into()))
    }
}
