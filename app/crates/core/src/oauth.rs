use crate::{
    assistant::{AssistantModelRecord, AuthMethod},
    error::AppError,
    service::AppService,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use ts_rs::TS;
use url::Url;
use uuid::Uuid;

pub const DEFAULT_KIMI_OAUTH_HOST_CN: &str = "https://auth.kimi.com";
pub const DEFAULT_KIMI_OAUTH_HOST_GLOBAL: &str = "https://auth.kimi.ai";
pub const DEFAULT_KIMI_OAUTH_CLIENT_ID: &str = "17e5f671-d194-4dfb-9706-5516cb48c098";
pub const OAUTH_SIGNIN_MSG: &str = "Kimi sign-in has expired or is missing; please sign in with Kimi again";

pub fn kimi_client_id() -> String {
    std::env::var("KEMPT_KIMI_OAUTH_CLIENT_ID")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_KIMI_OAUTH_CLIENT_ID.to_string())
}

pub fn resolve_oauth_host(oauth_host: Option<&str>, base_url: Option<&str>) -> Result<String, AppError> {
    let candidate = oauth_host
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if base_url.unwrap_or_default().contains("kimi.ai") {
                DEFAULT_KIMI_OAUTH_HOST_GLOBAL.to_string()
            } else {
                DEFAULT_KIMI_OAUTH_HOST_CN.to_string()
            }
        });
    let url = Url::parse(&candidate).map_err(|_| AppError::Validation("Invalid OAuth host URL".into()))?;
    let host = url.host_str().unwrap_or_default();
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    let allowed = url.scheme() == "https" || (cfg!(debug_assertions) && url.scheme() == "http" && loopback);
    if !allowed || !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation("OAuth host URL is not allowed".into()));
    }
    Ok(candidate.trim_end_matches('/').to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthToken {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub token_type: String,
    pub oauth_host: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    pub token_type: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceTokenPoll {
    Pending { slow_down: bool },
    Success(OAuthTokens),
    Denied,
    Expired,
}

#[async_trait::async_trait]
pub trait KimiOAuthClient: Send + Sync {
    async fn request_device_authorization(
        &self,
        oauth_host: &str,
        client_id: &str,
    ) -> Result<DeviceAuthorization, AppError>;

    async fn poll_device_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        device_code: &str,
    ) -> Result<DeviceTokenPoll, AppError>;

    async fn refresh_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError>;
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../contracts/generated/", rename_all = "camelCase")]
pub struct KimiOAuthStartRequest {
    #[serde(default)]
    #[ts(optional)]
    pub oauth_host: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../contracts/generated/", rename_all = "camelCase")]
pub struct KimiOAuthStartResponse {
    pub session_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    #[ts(type = "number")]
    pub expires_in: u64,
    #[ts(type = "number")]
    pub interval: u64,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../contracts/generated/", rename_all = "camelCase")]
pub struct KimiOAuthPollRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../../contracts/generated/")]
pub enum KimiOAuthPollStatus {
    Pending,
    Success,
    Denied,
    Expired,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../contracts/generated/", rename_all = "camelCase")]
pub struct KimiOAuthPollResponse {
    pub status: KimiOAuthPollStatus,
    #[ts(type = "number")]
    pub interval: u64,
}

fn error_detail(data: &Value) -> String {
    let raw = data
        .get("error_description")
        .or_else(|| data.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("unknown error");
    raw.chars().take(200).collect()
}

fn parse_token_set(data: &Value) -> Result<OAuthTokens, AppError> {
    let access_token = data
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::Network("OAuth response missing access_token".into()))?;
    let expires_in = data
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
        .ok_or_else(|| AppError::Network("OAuth response missing valid expires_in".into()))?;
    let refresh_token = data
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::to_string);
    let token_type = data
        .get("token_type")
        .and_then(Value::as_str)
        .unwrap_or("Bearer")
        .to_string();
    Ok(OAuthTokens {
        access_token: access_token.to_string(),
        refresh_token,
        expires_in,
        token_type,
    })
}

pub fn parse_device_authorization(status: u16, data: &Value) -> Result<DeviceAuthorization, AppError> {
    if status != 200 {
        return Err(AppError::Network(format!(
            "Kimi device authorization failed (HTTP {status}): {}",
            error_detail(data)
        )));
    }
    let required = |key: &str| {
        data.get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let user_code = required("user_code")
        .ok_or_else(|| AppError::Network("Device authorization missing user_code".into()))?;
    let device_code = required("device_code")
        .ok_or_else(|| AppError::Network("Device authorization missing device_code".into()))?;
    let verification_uri_complete = required("verification_uri_complete")
        .ok_or_else(|| AppError::Network("Device authorization missing verification_uri_complete".into()))?;
    Ok(DeviceAuthorization {
        device_code,
        user_code,
        verification_uri: data
            .get("verification_uri")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        verification_uri_complete,
        expires_in: data.get("expires_in").and_then(Value::as_u64).unwrap_or(300),
        interval: data.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1),
    })
}

pub fn parse_token_poll(status: u16, data: &Value) -> Result<DeviceTokenPoll, AppError> {
    if status == 200 {
        return parse_token_set(data).map(DeviceTokenPoll::Success);
    }
    match data.get("error").and_then(Value::as_str).unwrap_or("") {
        "authorization_pending" => Ok(DeviceTokenPoll::Pending { slow_down: false }),
        "slow_down" => Ok(DeviceTokenPoll::Pending { slow_down: true }),
        "access_denied" => Ok(DeviceTokenPoll::Denied),
        "expired_token" => Ok(DeviceTokenPoll::Expired),
        _ => Err(AppError::Network(format!(
            "Device token poll failed (HTTP {status}): {}",
            error_detail(data)
        ))),
    }
}

pub fn parse_token_refresh(status: u16, data: &Value) -> Result<OAuthTokens, AppError> {
    if status == 200 {
        return parse_token_set(data);
    }
    let code = data.get("error").and_then(Value::as_str).unwrap_or("");
    if status == 401 || code == "invalid_grant" {
        return Err(AppError::SecretStore(OAUTH_SIGNIN_MSG.into()));
    }
    Err(AppError::Network(format!(
        "Kimi token refresh failed (HTTP {status}): {}",
        error_detail(data)
    )))
}

pub struct ReqwestKimiOAuthClient {
    client: reqwest::Client,
}

impl ReqwestKimiOAuthClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }

    async fn post_form(&self, url: &str, params: &[(&str, &str)]) -> Result<(u16, Value), AppError> {
        let body = {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in params {
                serializer.append_pair(key, value);
            }
            serializer.finish()
        };
        let response = self
            .client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| AppError::Network(format!("Kimi OAuth request failed: {e}")))?;
        let status = response.status().as_u16();
        let data: Value = response.json().await.unwrap_or_else(|_| json!({}));
        Ok((status, data))
    }
}

impl Default for ReqwestKimiOAuthClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl KimiOAuthClient for ReqwestKimiOAuthClient {
    async fn request_device_authorization(
        &self,
        oauth_host: &str,
        client_id: &str,
    ) -> Result<DeviceAuthorization, AppError> {
        let url = format!("{}/api/oauth/device_authorization", oauth_host.trim_end_matches('/'));
        let (status, data) = self.post_form(&url, &[("client_id", client_id)]).await?;
        parse_device_authorization(status, &data)
    }

    async fn poll_device_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        device_code: &str,
    ) -> Result<DeviceTokenPoll, AppError> {
        let url = format!("{}/api/oauth/token", oauth_host.trim_end_matches('/'));
        let params = [
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        let (status, data) = self.post_form(&url, &params).await?;
        parse_token_poll(status, &data)
    }

    async fn refresh_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError> {
        let url = format!("{}/api/oauth/token", oauth_host.trim_end_matches('/'));
        let params = [
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ];
        let (status, data) = self.post_form(&url, &params).await?;
        parse_token_refresh(status, &data)
    }
}

#[derive(Debug, Clone)]
pub struct PendingOAuthSession {
    pub device_code: String,
    pub oauth_host: String,
    pub interval: u64,
    pub tokens: Option<StoredOAuthToken>,
    pub expires_at_ms: i64,
}

impl<R: crate::assistant::AssistantRepository> AppService<R> {
    pub(crate) fn lock_oauth_sessions(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, PendingOAuthSession>>, AppError> {
        let mut guard = self
            .oauth_sessions
            .lock()
            .map_err(|_| AppError::SecretStore("OAuth session lock failed".into()))?;
        let now_ms = Utc::now().timestamp_millis();
        guard.retain(|_, session| session.expires_at_ms > now_ms);
        Ok(guard)
    }

    pub async fn start_kimi_oauth(
        &self,
        request: KimiOAuthStartRequest,
    ) -> Result<KimiOAuthStartResponse, AppError> {
        let oauth_host = resolve_oauth_host(
            request.oauth_host.as_deref(),
            request.base_url.as_deref(),
        )?;
        let device = self
            .oauth_client
            .request_device_authorization(&oauth_host, &kimi_client_id())
            .await?;
        let lifetime_secs = device.expires_in.clamp(60, 900);
        let interval = device.interval.max(1);
        let session_id = Uuid::new_v4().to_string();
        self.lock_oauth_sessions()?.insert(
            session_id.clone(),
            PendingOAuthSession {
                device_code: device.device_code,
                oauth_host,
                interval,
                tokens: None,
                expires_at_ms: Utc::now().timestamp_millis() + lifetime_secs as i64 * 1000,
            },
        );
        Ok(KimiOAuthStartResponse {
            session_id,
            user_code: device.user_code,
            verification_uri: device.verification_uri,
            verification_uri_complete: device.verification_uri_complete,
            expires_in: lifetime_secs,
            interval,
        })
    }

    pub async fn poll_kimi_oauth(
        &self,
        session_id: &str,
    ) -> Result<KimiOAuthPollResponse, AppError> {
        let (device_code, oauth_host, interval) = {
            let guard = self.lock_oauth_sessions()?;
            let Some(session) = guard.get(session_id) else {
                return Ok(KimiOAuthPollResponse {
                    status: KimiOAuthPollStatus::Expired,
                    interval: 5,
                });
            };
            if session.tokens.is_some() {
                return Ok(KimiOAuthPollResponse {
                    status: KimiOAuthPollStatus::Success,
                    interval: session.interval,
                });
            }
            (
                session.device_code.clone(),
                session.oauth_host.clone(),
                session.interval,
            )
        };

        let outcome = self
            .oauth_client
            .poll_device_token(&oauth_host, &kimi_client_id(), &device_code)
            .await?;
        let mut guard = self.lock_oauth_sessions()?;
        match outcome {
            DeviceTokenPoll::Pending { slow_down } => {
                if let Some(session) = guard.get_mut(session_id) {
                    if slow_down {
                        session.interval += 5;
                    }
                    Ok(Self::poll_response(KimiOAuthPollStatus::Pending, session.interval))
                } else {
                    Ok(Self::poll_response(KimiOAuthPollStatus::Expired, interval))
                }
            }
            DeviceTokenPoll::Denied => {
                guard.remove(session_id);
                Ok(Self::poll_response(KimiOAuthPollStatus::Denied, interval))
            }
            DeviceTokenPoll::Expired => {
                guard.remove(session_id);
                Ok(Self::poll_response(KimiOAuthPollStatus::Expired, interval))
            }
            DeviceTokenPoll::Success(tokens) => {
                let refresh_token = tokens
                    .refresh_token
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        AppError::Network("OAuth token response missing refresh_token".into())
                    })?;
                let next_interval = if let Some(session) = guard.get_mut(session_id) {
                    let stored = StoredOAuthToken {
                        access_token: tokens.access_token,
                        refresh_token,
                        expires_at: Utc::now().timestamp() + tokens.expires_in - 30,
                        token_type: tokens.token_type,
                        oauth_host: session.oauth_host.clone(),
                    };
                    session.tokens = Some(stored);
                    session.interval
                } else {
                    return Ok(Self::poll_response(KimiOAuthPollStatus::Expired, interval));
                };
                Ok(Self::poll_response(KimiOAuthPollStatus::Success, next_interval))
            }
        }
    }

    fn poll_response(status: KimiOAuthPollStatus, interval: u64) -> KimiOAuthPollResponse {
        KimiOAuthPollResponse { status, interval }
    }

    pub(crate) async fn resolve_oauth_token(
        &self,
        oauth_session_id: Option<&str>,
        existing: Option<&AssistantModelRecord>,
    ) -> Result<StoredOAuthToken, AppError> {
        let session_token = match oauth_session_id {
            Some(sid) => self
                .lock_oauth_sessions()?
                .get(sid)
                .and_then(|session| session.tokens.clone()),
            None => None,
        };
        let (token, from_session) = if let Some(token) = session_token {
            (token, true)
        } else if let Some(record) = existing
            .filter(|r| r.model.auth_method == AuthMethod::OAuth && !r.secret_ref.is_empty())
        {
            let raw = self
                .secrets()?
                .get(&record.secret_ref)
                .map_err(|_| AppError::SecretStore(OAUTH_SIGNIN_MSG.into()))?;
            let parsed = serde_json::from_str::<StoredOAuthToken>(&raw)
                .map_err(|_| AppError::SecretStore(OAUTH_SIGNIN_MSG.into()))?;
            (parsed, false)
        } else {
            return Err(AppError::SecretStore(OAUTH_SIGNIN_MSG.into()));
        };

        if Utc::now().timestamp() < token.expires_at - 60 {
            return Ok(token);
        }
        let refreshed = self
            .oauth_client
            .refresh_token(&token.oauth_host, &kimi_client_id(), &token.refresh_token)
            .await?;
        let refresh_next = refreshed
            .refresh_token
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| token.refresh_token.clone());
        let updated = StoredOAuthToken {
            access_token: refreshed.access_token,
            refresh_token: refresh_next,
            expires_at: Utc::now().timestamp() + refreshed.expires_in - 30,
            token_type: refreshed.token_type,
            oauth_host: token.oauth_host.clone(),
        };
        if from_session {
            if let Some(sid) = oauth_session_id {
                if let Some(session) = self.lock_oauth_sessions()?.get_mut(sid) {
                    session.tokens = Some(updated.clone());
                }
            }
        } else if let Some(record) = existing {
            let json = serde_json::to_string(&updated)
                .map_err(|e| AppError::SecretStore(e.to_string()))?;
            self.secrets()?.set(&record.secret_ref, &json)?;
        }
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_host_resolution_and_validation() {
        assert_eq!(resolve_oauth_host(None, None).unwrap(), DEFAULT_KIMI_OAUTH_HOST_CN);
        assert_eq!(
            resolve_oauth_host(None, Some("https://api.kimi.ai/coding/v1")).unwrap(),
            DEFAULT_KIMI_OAUTH_HOST_GLOBAL
        );
        assert_eq!(
            resolve_oauth_host(Some("https://auth.kimi.com/"), None).unwrap(),
            "https://auth.kimi.com"
        );
        assert!(resolve_oauth_host(Some("http://evil.example.com"), None).is_err());
    }

    #[test]
    fn device_authorization_parser_validates_status_and_fields() {
        let ok = json!({
            "device_code": "dc",
            "user_code": "UC-123",
            "verification_uri": "https://www.kimi.com/code/authorize_device",
            "verification_uri_complete": "https://www.kimi.com/code/authorize_device?code=UC-123",
            "expires_in": 600,
            "interval": 5
        });
        let parsed = parse_device_authorization(200, &ok).unwrap();
        assert_eq!(parsed.user_code, "UC-123");
        assert_eq!(parsed.device_code, "dc");
        assert_eq!(parsed.expires_in, 600);

        assert!(parse_device_authorization(401, &json!({"error": "invalid_client"})).is_err());
        assert!(parse_device_authorization(200, &json!({"user_code": "UC"})).is_err());
    }

    #[test]
    fn token_poll_parser_maps_standard_errors() {
        assert_eq!(
            parse_token_poll(400, &json!({"error": "authorization_pending"})).unwrap(),
            DeviceTokenPoll::Pending { slow_down: false }
        );
        assert_eq!(
            parse_token_poll(400, &json!({"error": "slow_down"})).unwrap(),
            DeviceTokenPoll::Pending { slow_down: true }
        );
        assert_eq!(
            parse_token_poll(400, &json!({"error": "access_denied"})).unwrap(),
            DeviceTokenPoll::Denied
        );
        assert_eq!(
            parse_token_poll(400, &json!({"error": "expired_token"})).unwrap(),
            DeviceTokenPoll::Expired
        );
        let success = parse_token_poll(200, &json!({
            "access_token": "at", "refresh_token": "rt", "expires_in": 3600, "token_type": "Bearer"
        }))
        .unwrap();
        assert!(matches!(success, DeviceTokenPoll::Success(_)));
    }

    #[test]
    fn refresh_parser_classifies_auth_failures_for_relogin() {
        let invalid_grant = parse_token_refresh(400, &json!({"error": "invalid_grant"})).unwrap_err();
        assert_eq!(invalid_grant.code(), "SECRET_STORE");
        assert!(invalid_grant.to_string().contains("sign in with Kimi"));

        let server_error = parse_token_refresh(503, &json!({})).unwrap_err();
        assert_eq!(server_error.code(), "NETWORK");
    }
}
