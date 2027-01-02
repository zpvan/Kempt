mod common;

use common::assistant::{kimi_draft, minimax_draft, sample_model, sample_tokens, AssistantFixture};
use kempt_core::{
    assistant::{
        AssistantModel, AssistantModelRecord, AssistantRepository, AuthMethod,
        AvailableModelsRequest, Provider,
    },
    chat::ChatRequest,
    dispatch::dispatch,
    error::AppError,
    oauth::{
        DeviceTokenPoll, OAuthPollStatus, OAuthStartRequest, OAuthTokens, StoredOAuthToken,
        OAUTH_SIGNIN_MSG,
    },
    secrets::SecretStore,
};
use kempt_storage::{Database, SqliteRepository};

fn secret_ref_for(db_path: &std::path::Path, model_id: &str) -> (String, String) {
    let conn = rusqlite::Connection::open(db_path).unwrap();
    conn.query_row(
        "SELECT secret_ref, auth_method FROM assistant_models WHERE id = ?1",
        [model_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )
    .unwrap()
}

async fn login_session(fixture: &AssistantFixture) -> String {
    let start = fixture
        .service
        .start_oauth(OAuthStartRequest::default())
        .await
        .unwrap();
    fixture
        .oauth
        .push_poll(DeviceTokenPoll::Success(sample_tokens(
            "at-1", "rt-1", 3600,
        )));
    let polled = fixture.service.poll_oauth(&start.session_id).await.unwrap();
    assert_eq!(polled.status, kempt_core::oauth::OAuthPollStatus::Success);
    start.session_id
}

async fn save_oauth_model(fixture: &AssistantFixture) -> String {
    fixture.provider.set_model_ids(&["kimi-for-coding"]);
    let sid = login_session(fixture).await;
    let models = fixture
        .service
        .save_model(
            kimi_draft(
                AuthMethod::OAuth,
                "https://api.kimi.com/coding/v1",
                "kimi-for-coding",
            ),
            None,
            Some(sid),
        )
        .await
        .unwrap();
    models[0].id.clone()
}

#[tokio::test]
async fn oauth_start_rpc_hides_device_code_and_poll_is_idempotent() {
    let fixture = AssistantFixture::new();
    let started = dispatch(
        &fixture.service,
        "assistant.oauth.start",
        serde_json::json!({"provider": "kimi", "baseUrl": "https://api.kimi.com/coding/v1"}),
    )
    .await
    .unwrap();
    let serialized = serde_json::to_string(&started).unwrap();
    assert!(!serialized.contains("device-secret-001"));
    assert_eq!(started["userCode"], "KIMI-1234");
    let session_id = started["sessionId"].as_str().unwrap().to_string();

    fixture
        .oauth
        .push_poll(DeviceTokenPoll::Pending { slow_down: true });
    let pending = fixture.service.poll_oauth(&session_id).await.unwrap();
    assert_eq!(pending.status, kempt_core::oauth::OAuthPollStatus::Pending);
    assert_eq!(pending.interval, 10);

    fixture
        .oauth
        .push_poll(DeviceTokenPoll::Success(sample_tokens(
            "at-1", "rt-1", 3600,
        )));
    let done = fixture.service.poll_oauth(&session_id).await.unwrap();
    assert_eq!(done.status, kempt_core::oauth::OAuthPollStatus::Success);
    let again = fixture.service.poll_oauth(&session_id).await.unwrap();
    assert_eq!(again.status, kempt_core::oauth::OAuthPollStatus::Success);
}

#[tokio::test]
async fn oauth_poll_denied_and_expired_clear_sessions() {
    let fixture = AssistantFixture::new();
    let start = fixture
        .service
        .start_oauth(OAuthStartRequest::default())
        .await
        .unwrap();
    fixture.oauth.push_poll(DeviceTokenPoll::Denied);
    let denied = fixture.service.poll_oauth(&start.session_id).await.unwrap();
    assert_eq!(denied.status, kempt_core::oauth::OAuthPollStatus::Denied);
    let after = fixture.service.poll_oauth(&start.session_id).await.unwrap();
    assert_eq!(after.status, kempt_core::oauth::OAuthPollStatus::Expired);

    let start2 = fixture
        .service
        .start_oauth(OAuthStartRequest::default())
        .await
        .unwrap();
    fixture.oauth.push_poll(DeviceTokenPoll::Expired);
    let expired = fixture
        .service
        .poll_oauth(&start2.session_id)
        .await
        .unwrap();
    assert_eq!(expired.status, kempt_core::oauth::OAuthPollStatus::Expired);
}

#[tokio::test]
async fn oauth_save_persists_tokens_and_consumes_session() {
    let fixture = AssistantFixture::new();
    fixture.provider.set_model_ids(&["kimi-for-coding"]);
    let sid = login_session(&fixture).await;
    let models = fixture
        .service
        .save_model(
            kimi_draft(
                AuthMethod::OAuth,
                "https://api.kimi.com/coding/v1",
                "kimi-for-coding",
            ),
            None,
            Some(sid.clone()),
        )
        .await
        .unwrap();
    assert_eq!(models[0].auth_method, AuthMethod::OAuth);

    let (secret_ref, db_auth) = secret_ref_for(&fixture.db_path, &models[0].id);
    assert_eq!(db_auth, "oauth");
    assert!(secret_ref.starts_with("assistant-model/"));
    let stored = fixture.secrets.get(&secret_ref).unwrap();
    assert!(stored.contains("at-1") && stored.contains("rt-1"));

    let after = fixture.service.poll_oauth(&sid).await.unwrap();
    assert_eq!(after.status, kempt_core::oauth::OAuthPollStatus::Expired);
}

#[tokio::test]
async fn expired_token_refreshes_and_persists_updated_credentials() {
    let fixture = AssistantFixture::new();
    let model_id = save_oauth_model(&fixture).await;
    let (secret_ref, _) = secret_ref_for(&fixture.db_path, &model_id);

    let stale = StoredOAuthToken {
        access_token: "stale-at".into(),
        refresh_token: "rt-keep".into(),
        expires_at: 1,
        token_type: "Bearer".into(),
        oauth_host: "https://auth.kimi.com".into(),
        resource_url: None,
    };
    fixture
        .secrets
        .set(&secret_ref, &serde_json::to_string(&stale).unwrap())
        .unwrap();
    fixture.oauth.push_refresh(OAuthTokens {
        access_token: "at-fresh".into(),
        refresh_token: None,
        expires_in: 3600,
        token_type: "Bearer".into(),
        resource_url: None,
    });

    fixture
        .service
        .available_models(AvailableModelsRequest {
            id: Some(model_id.clone()),
            provider: Provider::Kimi,
            base_url: None,
            api_key: None,
            auth_method: None,
            oauth_session_id: None,
        })
        .await
        .unwrap();

    let calls = fixture.provider.model_calls();
    assert_eq!(calls.last().unwrap().1.as_deref(), Some("at-fresh"));
    let refreshed: StoredOAuthToken =
        serde_json::from_str(&fixture.secrets.get(&secret_ref).unwrap()).unwrap();
    assert_eq!(refreshed.access_token, "at-fresh");
    assert_eq!(refreshed.refresh_token, "rt-keep");
    assert_eq!(fixture.oauth.refresh_count(), 1);
}

#[tokio::test]
async fn failed_refresh_prompts_sign_in_without_sending_request() {
    let fixture = AssistantFixture::new();
    let model_id = save_oauth_model(&fixture).await;
    let (secret_ref, _) = secret_ref_for(&fixture.db_path, &model_id);
    let stale = StoredOAuthToken {
        access_token: "stale-at".into(),
        refresh_token: "rt-dead".into(),
        expires_at: 1,
        token_type: "Bearer".into(),
        oauth_host: "https://auth.kimi.com".into(),
        resource_url: None,
    };
    fixture
        .secrets
        .set(&secret_ref, &serde_json::to_string(&stale).unwrap())
        .unwrap();
    fixture
        .oauth
        .push_refresh_error(AppError::SecretStore(OAUTH_SIGNIN_MSG.into()));
    fixture.provider.push_chat(kempt_core::chat::ChatResult {
        text: "should not be called".into(),
        actions: vec![],
    });

    let calls_before = fixture.provider.model_calls().len();
    let err = fixture
        .service
        .chat(ChatRequest {
            workspace_id: "admin".into(),
            model_id: Some(model_id),
            session_id: None,
            message: "hello".into(),
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("sign in with Kimi"));
    assert!(fixture.service.list_sessions("admin").unwrap().is_empty());
    assert_eq!(fixture.provider.model_calls().len(), calls_before);
}
#[tokio::test]
async fn legacy_kimi_record_requires_credential_then_upgrades_secret_ref() {
    let fixture = AssistantFixture::new();
    let repo = SqliteRepository::new(Database::open(&fixture.db_path).unwrap());
    repo.save_model_record(&AssistantModelRecord {
        model: AssistantModel {
            id: "legacy-kimi".into(),
            provider: Provider::Kimi,
            name: "Legacy".into(),
            base_url: "https://api.moonshot.cn/v1".into(),
            model: "kimi-k2".into(),
            is_default: true,
            created_at: "2027-01-02T00:00:00+00:00".into(),
            auth_method: AuthMethod::ApiKey,
        },
        secret_ref: String::new(),
    })
    .unwrap();

    fixture.provider.set_model_ids(&["kimi-k2"]);
    fixture.provider.push_chat(kempt_core::chat::ChatResult {
        text: "hi".into(),
        actions: vec![],
    });
    let chat_err = fixture
        .service
        .chat(ChatRequest {
            workspace_id: "admin".into(),
            model_id: Some("legacy-kimi".into()),
            session_id: None,
            message: "hi".into(),
        })
        .await
        .unwrap_err();
    assert!(!chat_err.to_string().contains("KIMI_AGENTGW"));

    let mut draft = kimi_draft(AuthMethod::ApiKey, "https://api.moonshot.cn/v1", "kimi-k2");
    draft.id = Some("legacy-kimi".into());
    fixture
        .service
        .save_model(draft, Some("sk-kimi-key-123456".into()), None)
        .await
        .unwrap();

    let (secret_ref, mode) = secret_ref_for(&fixture.db_path, "legacy-kimi");
    assert_eq!(mode, "api_key");
    assert!(!secret_ref.is_empty());
    assert_eq!(
        fixture.secrets.get(&secret_ref).unwrap(),
        "sk-kimi-key-123456"
    );
}

#[tokio::test]
async fn switching_oauth_to_api_key_without_key_does_not_reuse_oauth_json() {
    let fixture = AssistantFixture::new();
    let model_id = save_oauth_model(&fixture).await;
    let mut draft = kimi_draft(
        AuthMethod::ApiKey,
        "https://api.kimi.com/coding/v1",
        "kimi-for-coding",
    );
    draft.id = Some(model_id);
    let err = fixture
        .service
        .save_model(draft, None, None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("API key"));
}

#[tokio::test]
async fn available_models_uses_edited_base_url_and_kimi_allows_fallback_save() {
    let fixture = AssistantFixture::new();
    let saved = fixture
        .service
        .save_model(sample_model(), Some("minimax-secret-key".into()), None)
        .await
        .unwrap();
    fixture
        .service
        .available_models(AvailableModelsRequest {
            id: Some(saved[0].id.clone()),
            provider: Provider::MiniMax,
            base_url: Some("https://api.minimax.cn/v1".into()),
            api_key: None,
            auth_method: None,
            oauth_session_id: None,
        })
        .await
        .unwrap();
    assert_eq!(
        fixture.provider.model_calls().last().unwrap().0,
        "https://api.minimax.cn/v1"
    );

    fixture.provider.set_fail_models(true);
    fixture.provider.set_model_ids(&["different-model"]);
    let kimi_models = fixture
        .service
        .save_model(
            kimi_draft(
                AuthMethod::ApiKey,
                "https://api.moonshot.cn/v1",
                "custom-kimi-id",
            ),
            Some("sk-custom-key-1234".into()),
            None,
        )
        .await
        .unwrap();
    assert!(kimi_models.iter().any(|m| m.model == "custom-kimi-id"));
}

#[tokio::test]
async fn kimi_fallback_list_allows_model_not_in_fallback_candidates() {
    let fixture = AssistantFixture::new();
    fixture.provider.set_model_ids(&["kimi-for-coding"]);
    let session_id = login_session(&fixture).await;
    fixture.provider.set_fail_models(true);
    let models = fixture
        .service
        .save_model(
            kimi_draft(
                AuthMethod::OAuth,
                "https://api.kimi.com/coding/v1",
                "k3-256k-custom",
            ),
            None,
            Some(session_id),
        )
        .await
        .unwrap();
    assert!(models.iter().any(|m| m.model == "k3-256k-custom"));
}

#[tokio::test]
async fn missing_keychain_secret_for_oauth_prompts_sign_in() {
    let fixture = AssistantFixture::new();
    let model_id = save_oauth_model(&fixture).await;
    let (secret_ref, _) = secret_ref_for(&fixture.db_path, &model_id);
    fixture.secrets.delete(&secret_ref).unwrap();

    let err = fixture
        .service
        .available_models(AvailableModelsRequest {
            id: Some(model_id),
            provider: Provider::Kimi,
            base_url: None,
            api_key: None,
            auth_method: None,
            oauth_session_id: None,
        })
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("sign in with Kimi"),
        "unexpected error: {err}"
    );
}

fn mm_resource_tokens(access: &str, refresh: &str, expires_in: i64, url: &str) -> OAuthTokens {
    let mut t = sample_tokens(access, refresh, expires_in);
    t.resource_url = Some(url.to_string());
    t
}

async fn mm_login(fixture: &AssistantFixture, tokens: OAuthTokens) -> String {
    let req = OAuthStartRequest {
        provider: Provider::MiniMax,
        oauth_host: None,
        base_url: Some("https://api.minimaxi.com/anthropic".into()),
    };
    let started = fixture.service.start_oauth(req).await.unwrap();
    let mm = &fixture.minimax_oauth;
    mm.push_poll(DeviceTokenPoll::Pending { slow_down: false });
    let p1 = fixture
        .service
        .poll_oauth(&started.session_id)
        .await
        .unwrap();
    assert_eq!(p1.status, OAuthPollStatus::Pending);
    mm.push_poll(DeviceTokenPoll::Success(tokens));
    let p2 = fixture
        .service
        .poll_oauth(&started.session_id)
        .await
        .unwrap();
    assert_eq!(p2.status, OAuthPollStatus::Success);
    started.session_id
}

#[tokio::test]
async fn minimax_oauth_start_rpc_hides_code_verifier() {
    let fixture = AssistantFixture::new();
    let started = dispatch(
        &fixture.service,
        "assistant.oauth.start",
        serde_json::json!({"provider": "minimax", "baseUrl": "https://api.minimaxi.com/anthropic"}),
    )
    .await
    .unwrap();
    let serialized = serde_json::to_string(&started).unwrap();
    assert!(!serialized.contains("codeVerifier"));
    assert!(!serialized.contains("minimax-code-verifier-super-secret"));
    assert_eq!(started["userCode"], "MM12-3456");
}

#[tokio::test]
async fn minimax_oauth_save_uses_resource_url_and_keeps_custom_base_url() {
    let fixture = AssistantFixture::new();
    fixture.provider.set_model_ids(&["MiniMax-M3"]);
    let resource = "https://resource-1.minimaxi.com/anthropic/";
    let sid = mm_login(
        &fixture,
        mm_resource_tokens("mm-at-1", "mm-rt-1", 3600, resource),
    )
    .await;
    let saved = fixture
        .service
        .save_model(
            minimax_draft(
                AuthMethod::OAuth,
                "https://api.minimaxi.com/anthropic",
                "MiniMax-M3",
            ),
            None,
            Some(sid),
        )
        .await
        .unwrap();
    assert_eq!(saved[0].auth_method, AuthMethod::OAuth);
    assert_eq!(
        saved[0].base_url,
        "https://resource-1.minimaxi.com/anthropic"
    );
    let (secret_ref, db_auth) = secret_ref_for(&fixture.db_path, &saved[0].id);
    assert_eq!(db_auth, "oauth");
    let raw = fixture.secrets.get(&secret_ref).unwrap();
    let stored: StoredOAuthToken = serde_json::from_str(&raw).unwrap();
    assert_eq!(stored.access_token, "mm-at-1");
    assert_eq!(
        stored.resource_url.as_deref(),
        Some("https://resource-1.minimaxi.com/anthropic/")
    );
}

#[tokio::test]
async fn minimax_oauth_keeps_custom_base_url_and_refreshes_token() {
    let fixture = AssistantFixture::new();
    fixture.provider.set_model_ids(&["MiniMax-M3"]);
    let sid = mm_login(
        &fixture,
        mm_resource_tokens(
            "mm-at-old",
            "mm-rt-old",
            3600,
            "https://res.example.com/anthropic",
        ),
    )
    .await;
    let custom_base = "https://api.minimaxi.com/anthropic/v1";
    let saved = fixture
        .service
        .save_model(
            minimax_draft(AuthMethod::OAuth, custom_base, "MiniMax-M3"),
            None,
            Some(sid),
        )
        .await
        .unwrap();
    assert_eq!(saved[0].base_url, custom_base);
    let model_id = saved[0].id.clone();
    let (secret_ref, _) = secret_ref_for(&fixture.db_path, &model_id);

    let stale = StoredOAuthToken {
        access_token: "mm-stale".into(),
        refresh_token: "mm-rt-keep".into(),
        expires_at: 1,
        token_type: "Bearer".into(),
        oauth_host: "https://account.minimaxi.com".into(),
        resource_url: None,
    };
    fixture
        .secrets
        .set(&secret_ref, &serde_json::to_string(&stale).unwrap())
        .unwrap();
    let mut fresh_tokens = sample_tokens("mm-at-fresh", "unused", 3600);
    fresh_tokens.refresh_token = None;
    fresh_tokens.resource_url = Some("https://res.example.com/new".into());
    fixture.minimax_oauth.push_refresh(fresh_tokens);
    fixture
        .service
        .available_models(AvailableModelsRequest {
            id: Some(model_id.clone()),
            provider: Provider::MiniMax,
            base_url: None,
            api_key: None,
            auth_method: None,
            oauth_session_id: None,
        })
        .await
        .unwrap();
    assert_eq!(
        fixture.provider.model_calls().last().unwrap().1.as_deref(),
        Some("mm-at-fresh")
    );
    let refreshed: StoredOAuthToken =
        serde_json::from_str(&fixture.secrets.get(&secret_ref).unwrap()).unwrap();
    assert_eq!(refreshed.refresh_token, "mm-rt-keep");
    assert_eq!(
        refreshed.resource_url.as_deref(),
        Some("https://res.example.com/new")
    );
    assert_eq!(fixture.minimax_oauth.refresh_count(), 1);

    fixture.secrets.delete(&secret_ref).unwrap();
    let missing_err = fixture
        .service
        .available_models(AvailableModelsRequest {
            id: Some(model_id),
            provider: Provider::MiniMax,
            base_url: None,
            api_key: None,
            auth_method: None,
            oauth_session_id: None,
        })
        .await
        .unwrap_err();
    assert!(
        missing_err.to_string().contains("sign in with MiniMax"),
        "unexpected error: {missing_err}"
    );
}

#[tokio::test]
async fn minimax_oauth_allows_fallback_save_and_urls_differ_for_api_key() {
    let fixture = AssistantFixture::new();
    let sid = mm_login(&fixture, sample_tokens("mm-at-x", "mm-rt-x", 3600)).await;
    fixture.provider.set_fail_models(true);
    fixture.provider.set_model_ids(&["other-model"]);
    let custom = fixture
        .service
        .save_model(
            minimax_draft(
                AuthMethod::OAuth,
                "https://custom-mm.example.com/api",
                "MiniMax-Custom-Model",
            ),
            None,
            Some(sid),
        )
        .await
        .unwrap();
    assert!(custom.iter().any(|m| m.model == "MiniMax-Custom-Model"));

    let api_key_err = fixture
        .service
        .save_model(
            minimax_draft(
                AuthMethod::ApiKey,
                "https://api.minimax.cn/v1",
                "Custom-Not-Listed",
            ),
            Some("minimax-api-key-123456".into()),
            None,
        )
        .await
        .unwrap_err();
    assert!(api_key_err.to_string().contains("Mock models failure"));

    let bad_host_err = fixture
        .service
        .save_model(
            minimax_draft(
                AuthMethod::ApiKey,
                "https://custom-mm.example.com/api",
                "MiniMax-M3",
            ),
            Some("minimax-api-key-123456".into()),
            None,
        )
        .await
        .unwrap_err();
    assert!(bad_host_err.to_string().contains("MiniMax provider host"));
}
