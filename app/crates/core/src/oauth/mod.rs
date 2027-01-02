pub mod kimi;
pub mod minimax;

pub use kimi::{
    ReqwestKimiOAuthClient, DEFAULT_KIMI_OAUTH_CLIENT_ID, DEFAULT_KIMI_OAUTH_HOST_CN,
    DEFAULT_KIMI_OAUTH_HOST_GLOBAL,
};
pub use minimax::ReqwestMiniMaxOAuthClient;

use crate::{
    assistant::{AuthMethod, Provider},
    error::AppError,
    service::AppService,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use ts_rs::TS;
use url::Url;
use uuid::Uuid;

pub const OAUTH_SIGNIN_MSG: &str =
    "Kimi sign-in has expired or is missing; please sign in with Kimi again";
pub const MINIMAX_SIGNIN_MSG: &str =
    "MiniMax sign-in has expired or is missing; please sign in with MiniMax again";

pub fn oauth_signin_msg(provider: Provider) -> &'static str {
    match provider {
        Provider::Kimi => OAUTH_SIGNIN_MSG,
        Provider::MiniMax => MINIMAX_SIGNIN_MSG,
    }
}

pub fn client_id_for(provider: Provider) -> String {
    let (env_key, default_value) = match provider {
        Provider::Kimi => ("KEMPT_KIMI_OAUTH_CLIENT_ID", DEFAULT_KIMI_OAUTH_CLIENT_ID),
        Provider::MiniMax => (
            "KEMPT_MINIMAX_OAUTH_CLIENT_ID",
            minimax::DEFAULT_MINIMAX_OAUTH_CLIENT_ID,
        ),
    };
    std::env::var(env_key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default_value.to_string())
}

fn validated_oauth_host(candidate: &str) -> Result<String, AppError> {
    let candidate = candidate.trim().trim_end_matches('/');
    let url =
        Url::parse(candidate).map_err(|_| AppError::Validation("Invalid OAuth host URL".into()))?;
    let host = url.host_str().unwrap_or_default();
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    let allowed =
        url.scheme() == "https" || (cfg!(debug_assertions) && url.scheme() == "http" && loopback);
    if !allowed || !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation("OAuth host URL is not allowed".into()));
    }
    Ok(candidate.to_string())
}

pub fn resolve_oauth_host(
    provider: Provider,
    oauth_host: Option<&str>,
    base_url: Option<&str>,
) -> Result<String, AppError> {
    if let Some(explicit) = oauth_host.map(str::trim).filter(|value| !value.is_empty()) {
        return validated_oauth_host(explicit);
    }
    let inferred = match provider {
        Provider::Kimi => {
            if base_url.unwrap_or_default().contains("kimi.ai") {
                DEFAULT_KIMI_OAUTH_HOST_GLOBAL
            } else {
                DEFAULT_KIMI_OAUTH_HOST_CN
            }
        }
        Provider::MiniMax => {
            let is_global = base_url
                .and_then(|raw| Url::parse(raw).ok())
                .and_then(|u| u.host_str().map(str::to_string))
                .map(|h| h.ends_with("minimax.io"))
                .unwrap_or(false);
            if is_global {
                minimax::DEFAULT_MINIMAX_OAUTH_HOST_GLOBAL
            } else {
                minimax::DEFAULT_MINIMAX_OAUTH_HOST_CN
            }
        }
    };
    validated_oauth_host(inferred)
}

pub fn pkce_challenge_s256(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn generate_pkce() -> (String, String) {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = pkce_challenge_s256(&verifier);
    (verifier, challenge)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowGrant {
    Kimi {
        device_code: String,
    },
    MiniMax {
        user_code: String,
        code_verifier: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    pub token_type: String,
    pub resource_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthToken {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub token_type: String,
    pub oauth_host: String,
    #[serde(default)]
    pub resource_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StartedFlow {
    pub grant: FlowGrant,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at_ms: i64,
    pub interval_secs: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceTokenPoll {
    Pending { slow_down: bool },
    Success(OAuthTokens),
    Denied,
    Expired,
}

#[async_trait::async_trait]
pub trait OAuthClient: Send + Sync {
    async fn start_flow(&self, oauth_host: &str, client_id: &str) -> Result<StartedFlow, AppError>;

    async fn poll_flow(
        &self,
        oauth_host: &str,
        client_id: &str,
        grant: &FlowGrant,
    ) -> Result<DeviceTokenPoll, AppError>;

    async fn refresh_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError>;
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct OAuthStartRequest {
    pub provider: Provider,
    #[serde(default)]
    #[ts(optional)]
    pub oauth_host: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub base_url: Option<String>,
}

impl Default for OAuthStartRequest {
    fn default() -> Self {
        Self {
            provider: Provider::Kimi,
            oauth_host: None,
            base_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct OAuthStartResponse {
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
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct OAuthPollRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../../contracts/generated/")]
pub enum OAuthPollStatus {
    Pending,
    Success,
    Denied,
    Expired,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct OAuthPollResponse {
    pub status: OAuthPollStatus,
    #[ts(type = "number")]
    pub interval: u64,
}

#[derive(Debug, Clone)]
pub struct PendingOAuthSession {
    pub provider: Provider,
    pub grant: FlowGrant,
    pub oauth_host: String,
    pub interval: u64,
    pub tokens: Option<StoredOAuthToken>,
    pub expires_at_ms: i64,
}

fn non_blank(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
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

    pub async fn start_oauth(
        &self,
        request: OAuthStartRequest,
    ) -> Result<OAuthStartResponse, AppError> {
        let provider = request.provider;
        let oauth_host = resolve_oauth_host(
            provider,
            request.oauth_host.as_deref(),
            request.base_url.as_deref(),
        )?;
        let flow = self
            .oauth_client_for(provider)
            .start_flow(&oauth_host, &client_id_for(provider))
            .await?;
        let now_ms = Utc::now().timestamp_millis();
        let lifetime_secs = (((flow.expires_at_ms - now_ms) / 1000).max(60)).min(900) as u64;
        let interval = flow.interval_secs.max(1);
        let session_id = Uuid::new_v4().to_string();
        self.lock_oauth_sessions()?.insert(
            session_id.clone(),
            PendingOAuthSession {
                provider,
                grant: flow.grant,
                oauth_host,
                interval,
                tokens: None,
                expires_at_ms: now_ms + lifetime_secs as i64 * 1000,
            },
        );
        Ok(OAuthStartResponse {
            session_id,
            user_code: flow.user_code,
            verification_uri: flow.verification_uri.clone(),
            verification_uri_complete: flow.verification_uri,
            expires_in: lifetime_secs,
            interval,
        })
    }

    pub async fn poll_oauth(&self, session_id: &str) -> Result<OAuthPollResponse, AppError> {
        let (provider, grant, oauth_host, interval) = {
            let guard = self.lock_oauth_sessions()?;
            let Some(session) = guard.get(session_id) else {
                return Ok(Self::poll_response(OAuthPollStatus::Expired, 5));
            };
            if session.tokens.is_some() {
                return Ok(Self::poll_response(
                    OAuthPollStatus::Success,
                    session.interval,
                ));
            }
            (
                session.provider,
                session.grant.clone(),
                session.oauth_host.clone(),
                session.interval,
            )
        };

        let outcome = self
            .oauth_client_for(provider)
            .poll_flow(&oauth_host, &client_id_for(provider), &grant)
            .await?;
        let mut guard = self.lock_oauth_sessions()?;
        match outcome {
            DeviceTokenPoll::Pending { slow_down } => {
                if let Some(session) = guard.get_mut(session_id) {
                    if slow_down {
                        session.interval += 5;
                    }
                    Ok(Self::poll_response(
                        OAuthPollStatus::Pending,
                        session.interval,
                    ))
                } else {
                    Ok(Self::poll_response(OAuthPollStatus::Expired, interval))
                }
            }
            DeviceTokenPoll::Denied => {
                guard.remove(session_id);
                Ok(Self::poll_response(OAuthPollStatus::Denied, interval))
            }
            DeviceTokenPoll::Expired => {
                guard.remove(session_id);
                Ok(Self::poll_response(OAuthPollStatus::Expired, interval))
            }
            DeviceTokenPoll::Success(tokens) => {
                let refresh_token = tokens
                    .refresh_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        AppError::Network("OAuth token response missing refresh_token".into())
                    })?
                    .to_string();
                let next_interval = if let Some(session) = guard.get_mut(session_id) {
                    let stored = StoredOAuthToken {
                        access_token: tokens.access_token,
                        refresh_token,
                        expires_at: Utc::now().timestamp() + tokens.expires_in - 30,
                        token_type: tokens.token_type,
                        oauth_host: session.oauth_host.clone(),
                        resource_url: non_blank(tokens.resource_url),
                    };
                    session.tokens = Some(stored);
                    session.interval
                } else {
                    return Ok(Self::poll_response(OAuthPollStatus::Expired, interval));
                };
                Ok(Self::poll_response(OAuthPollStatus::Success, next_interval))
            }
        }
    }

    fn poll_response(status: OAuthPollStatus, interval: u64) -> OAuthPollResponse {
        OAuthPollResponse { status, interval }
    }

    pub(crate) async fn resolve_oauth_token(
        &self,
        provider: Provider,
        oauth_session_id: Option<&str>,
        existing: Option<&crate::assistant::AssistantModelRecord>,
    ) -> Result<StoredOAuthToken, AppError> {
        let signin_msg = oauth_signin_msg(provider);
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
                .map_err(|_| AppError::SecretStore(signin_msg.into()))?;
            let parsed = serde_json::from_str::<StoredOAuthToken>(&raw)
                .map_err(|_| AppError::SecretStore(signin_msg.into()))?;
            (parsed, false)
        } else {
            return Err(AppError::SecretStore(signin_msg.into()));
        };

        if Utc::now().timestamp() < token.expires_at - 60 {
            return Ok(token);
        }
        let refreshed = self
            .oauth_client_for(provider)
            .refresh_token(
                &token.oauth_host,
                &client_id_for(provider),
                &token.refresh_token,
            )
            .await?;
        let refresh_next =
            non_blank(refreshed.refresh_token).unwrap_or_else(|| token.refresh_token.clone());
        let updated = StoredOAuthToken {
            access_token: refreshed.access_token,
            refresh_token: refresh_next,
            expires_at: Utc::now().timestamp() + refreshed.expires_in - 30,
            token_type: refreshed.token_type,
            oauth_host: token.oauth_host.clone(),
            resource_url: non_blank(refreshed.resource_url).or(token.resource_url),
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
        assert_eq!(
            resolve_oauth_host(Provider::Kimi, None, None).unwrap(),
            DEFAULT_KIMI_OAUTH_HOST_CN
        );
        assert_eq!(
            resolve_oauth_host(Provider::Kimi, None, Some("https://api.kimi.ai/coding/v1"))
                .unwrap(),
            DEFAULT_KIMI_OAUTH_HOST_GLOBAL
        );
        assert_eq!(
            resolve_oauth_host(Provider::MiniMax, None, None).unwrap(),
            minimax::DEFAULT_MINIMAX_OAUTH_HOST_CN
        );
        assert_eq!(
            resolve_oauth_host(
                Provider::MiniMax,
                None,
                Some("https://api.minimax.io/anthropic")
            )
            .unwrap(),
            minimax::DEFAULT_MINIMAX_OAUTH_HOST_GLOBAL
        );
        assert_eq!(
            resolve_oauth_host(Provider::Kimi, Some("https://auth.kimi.com/"), None).unwrap(),
            "https://auth.kimi.com"
        );
        assert!(resolve_oauth_host(Provider::Kimi, Some("http://evil.example.com"), None).is_err());
        assert!(resolve_oauth_host(
            Provider::MiniMax,
            Some("https://user:pw@account.minimaxi.com"),
            None
        )
        .is_err());
    }

    #[test]
    fn pkce_s256_matches_rfc7636_vector() {
        assert_eq!(
            pkce_challenge_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (verifier, challenge) = generate_pkce();
        assert_eq!(verifier.len(), 43);
        assert!(verifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(pkce_challenge_s256(&verifier), challenge);
    }
}
