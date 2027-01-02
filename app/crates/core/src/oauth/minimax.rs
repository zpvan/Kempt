use super::{
    generate_pkce, DeviceTokenPoll, FlowGrant, OAuthClient, OAuthTokens, StartedFlow,
    MINIMAX_SIGNIN_MSG,
};
use crate::error::AppError;
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

pub const DEFAULT_MINIMAX_OAUTH_HOST_CN: &str = "https://account.minimaxi.com";
pub const DEFAULT_MINIMAX_OAUTH_HOST_GLOBAL: &str = "https://account.minimax.io";
pub const DEFAULT_MINIMAX_OAUTH_CLIENT_ID: &str = "78257093-7e40-4613-99e0-527b14b39113";
pub const MINIMAX_OAUTH_SCOPE: &str = "group_id profile model.completion";

fn base_resp_failed(data: &Value) -> bool {
    data.get("base_resp")
        .and_then(|b| b.get("status_code"))
        .and_then(Value::as_i64)
        .map(|code| code != 0)
        .unwrap_or(false)
}

fn error_detail(data: &Value) -> String {
    let raw = data
        .get("error_description")
        .or_else(|| data.get("error"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            data.get("base_resp")
                .and_then(|b| b.get("status_msg"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown error".to_string());
    raw.chars().take(200).collect()
}

fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn relative_expires_in_secs(data: &Value, now_ms: i64) -> i64 {
    let now_secs = now_ms / 1000;
    let raw = data
        .get("expired_in")
        .or_else(|| data.get("expires_in"))
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    if raw < 1_000_000_000 {
        raw.max(1)
    } else if raw < 100_000_000_000 {
        (raw - now_secs).max(60)
    } else {
        (raw / 1000 - now_secs).max(60)
    }
}

fn mm_tokens(data: &Value, now_ms: i64) -> Result<OAuthTokens, AppError> {
    let access_token = non_empty_str(data.get("access_token"))
        .ok_or_else(|| AppError::Network("MiniMax OAuth response missing access_token".into()))?;
    let expires_in = relative_expires_in_secs(data, now_ms);
    if expires_in <= 0 {
        return Err(AppError::Network(
            "MiniMax OAuth response has invalid expiry".into(),
        ));
    }
    let resource_url = non_empty_str(data.get("resource_url"))
        .or_else(|| non_empty_str(data.get("resourceUrl")))
        .map(str::to_string);
    let result = OAuthTokens {
        access_token: access_token.to_string(),
        refresh_token: non_empty_str(data.get("refresh_token")).map(str::to_string),
        expires_in,
        token_type: non_empty_str(data.get("token_type"))
            .unwrap_or("Bearer")
            .to_string(),
        resource_url,
    };
    Ok(result)
}

#[derive(Debug, Clone, PartialEq)]
pub struct MiniMaxDeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at_ms: i64,
    pub interval_secs: u64,
}

pub fn parse_device_code(
    status: u16,
    data: &Value,
    expected_state: &str,
    now_ms: i64,
) -> Result<MiniMaxDeviceCode, AppError> {
    if !(200..300).contains(&status) || base_resp_failed(data) {
        return Err(AppError::Network(format!(
            "MiniMax device authorization failed (HTTP {status}): {}",
            error_detail(data)
        )));
    }
    if let Some(returned) = non_empty_str(data.get("state")) {
        if returned != expected_state {
            return Err(AppError::Network("MiniMax OAuth state mismatch".into()));
        }
    }
    let user_code = non_empty_str(data.get("user_code"))
        .ok_or_else(|| AppError::Network("MiniMax device code missing user_code".into()))?;
    let uri = non_empty_str(data.get("verification_uri"))
        .or_else(|| non_empty_str(data.get("verification_uri_complete")))
        .ok_or_else(|| AppError::Network("MiniMax device code missing verification_uri".into()))?;
    let interval_ms = data
        .get("interval")
        .and_then(Value::as_i64)
        .unwrap_or(2000)
        .max(0);
    let interval_secs = (interval_ms / 1000).max(2) as u64;
    let raw_expiry = data
        .get("expired_in")
        .and_then(Value::as_i64)
        .unwrap_or(300);
    let expires_at_ms = if raw_expiry > 100_000_000_000 {
        raw_expiry
    } else {
        now_ms + raw_expiry * 1000
    };
    let parsed = MiniMaxDeviceCode {
        user_code: user_code.to_string(),
        verification_uri: uri.to_string(),
        expires_at_ms,
        interval_secs,
    };
    Ok(parsed)
}

pub fn parse_poll_response(
    status: u16,
    data: &Value,
    now_ms: i64,
) -> Result<DeviceTokenPoll, AppError> {
    if status >= 500 {
        return Err(AppError::Network(format!(
            "MiniMax token poll failed (HTTP {status}): {}",
            error_detail(data)
        )));
    }
    let err_code = data.get("error").and_then(Value::as_str).unwrap_or("");
    if err_code == "expired_token" {
        return Ok(DeviceTokenPoll::Expired);
    }
    let state_field = data.get("status").and_then(Value::as_str).unwrap_or("");
    if state_field == "pending" || err_code == "authorization_pending" {
        return Ok(DeviceTokenPoll::Pending { slow_down: false });
    }
    if state_field == "error" || !err_code.is_empty() || base_resp_failed(data) {
        return Ok(DeviceTokenPoll::Denied);
    }
    if (200..300).contains(&status) {
        return mm_tokens(data, now_ms).map(DeviceTokenPoll::Success);
    }
    Err(AppError::Network(format!(
        "MiniMax token poll failed (HTTP {status}): {}",
        error_detail(data)
    )))
}

pub fn parse_refresh_response(
    status: u16,
    data: &Value,
    now_ms: i64,
) -> Result<OAuthTokens, AppError> {
    let has_error_field = data
        .get("error")
        .and_then(Value::as_str)
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    let status_error = data.get("status").and_then(Value::as_str) == Some("error");
    if (200..300).contains(&status) && !has_error_field && !status_error && !base_resp_failed(data)
    {
        if let Ok(tokens) = mm_tokens(data, now_ms) {
            return Ok(tokens);
        }
    }
    if status >= 500 {
        return Err(AppError::Network(format!(
            "MiniMax token refresh failed (HTTP {status}): {}",
            error_detail(data)
        )));
    }
    Err(AppError::SecretStore(MINIMAX_SIGNIN_MSG.into()))
}

pub struct ReqwestMiniMaxOAuthClient {
    client: reqwest::Client,
}

impl ReqwestMiniMaxOAuthClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }

    async fn post_form(
        &self,
        url: &str,
        params: &[(&str, &str)],
        request_id: Option<&str>,
    ) -> Result<(u16, Value), AppError> {
        let body = {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in params {
                serializer.append_pair(key, value);
            }
            serializer.finish()
        };
        let mut builder = self
            .client
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body);
        if let Some(id) = request_id {
            builder = builder.header("x-request-id", id);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| AppError::Network(format!("MiniMax OAuth request failed: {e}")))?;
        let status = response.status().as_u16();
        let data: Value = response.json().await.unwrap_or_else(|_| json!({}));
        Ok((status, data))
    }
}

impl Default for ReqwestMiniMaxOAuthClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl OAuthClient for ReqwestMiniMaxOAuthClient {
    async fn start_flow(&self, oauth_host: &str, client_id: &str) -> Result<StartedFlow, AppError> {
        let (verifier, challenge) = generate_pkce();
        let state = Uuid::new_v4().to_string();
        let request_id = Uuid::new_v4().to_string();
        let url = format!("{}/oauth2/device/code", oauth_host.trim_end_matches('/'));
        let params = [
            ("response_type", "code"),
            ("client_id", client_id),
            ("scope", MINIMAX_OAUTH_SCOPE),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ];
        let (status, data) = self.post_form(&url, &params, Some(&request_id)).await?;
        let now_ms = Utc::now().timestamp_millis();
        let dc = parse_device_code(status, &data, &state, now_ms)?;
        let flow = StartedFlow {
            grant: FlowGrant::MiniMax {
                user_code: dc.user_code.clone(),
                code_verifier: verifier,
            },
            user_code: dc.user_code,
            verification_uri: dc.verification_uri,
            expires_at_ms: dc.expires_at_ms,
            interval_secs: dc.interval_secs,
        };
        Ok(flow)
    }

    async fn poll_flow(
        &self,
        oauth_host: &str,
        client_id: &str,
        grant: &FlowGrant,
    ) -> Result<DeviceTokenPoll, AppError> {
        let FlowGrant::MiniMax {
            user_code,
            code_verifier,
        } = grant
        else {
            return Err(AppError::Validation(
                "OAuth grant does not match MiniMax".into(),
            ));
        };
        let url = format!("{}/oauth2/token", oauth_host.trim_end_matches('/'));
        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:user_code"),
            ("client_id", client_id),
            ("user_code", user_code.as_str()),
            ("code_verifier", code_verifier.as_str()),
        ];
        let (status, data) = self.post_form(&url, &params, None).await?;
        parse_poll_response(status, &data, Utc::now().timestamp_millis())
    }

    async fn refresh_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError> {
        let url = format!("{}/oauth2/token", oauth_host.trim_end_matches('/'));
        let params = [
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
        ];
        let (status, data) = self.post_form(&url, &params, None).await?;
        parse_refresh_response(status, &data, Utc::now().timestamp_millis())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_matches_rfc7636_vector() {
        assert_eq!(
            super::super::pkce_challenge_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (verifier, challenge) = generate_pkce();
        assert_eq!(verifier.len(), 43);
        assert!(verifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(super::super::pkce_challenge_s256(&verifier), challenge);
    }

    #[test]
    fn device_code_parses_real_sample() {
        let data = json!({
            "base_resp": {"status_code": 0, "status_msg": "success"},
            "expired_in": 1798888179741i64,
            "interval": 3000,
            "state": "state-abc",
            "user_code": "GKPZ-36M8",
            "verification_uri": "https://platform.minimaxi.com/oauth-authorize?user_code=GKPZ-36M8&client=x"
        });
        let parsed = parse_device_code(200, &data, "state-abc", 1_700_000_000_000).unwrap();
        assert_eq!(parsed.user_code, "GKPZ-36M8");
        assert_eq!(parsed.interval_secs, 3);
        assert_eq!(parsed.expires_at_ms, 1_798_888_179_741);
        assert_eq!(
            parsed.verification_uri,
            "https://platform.minimaxi.com/oauth-authorize?user_code=GKPZ-36M8&client=x"
        );
        assert!(parse_device_code(200, &data, "other-state", 1_700_000_000_000).is_err());
        let failed = json!({"base_resp": {"status_code": 1001, "status_msg": "bad"}});
        assert!(parse_device_code(200, &failed, "state-abc", 1_700_000_000_000).is_err());
    }

    #[test]
    fn poll_handles_pending_denied_and_expiry_units() {
        let pending = json!({"status": "pending"});
        assert_eq!(
            parse_poll_response(200, &pending, 1_700_000_000_000).unwrap(),
            DeviceTokenPoll::Pending { slow_down: false }
        );
        let denied = json!({"status": "error"});
        assert_eq!(
            parse_poll_response(200, &denied, 1_700_000_000_000).unwrap(),
            DeviceTokenPoll::Denied
        );

        let now_ms = 1_700_000_000_000i64;
        let now_secs = now_ms / 1000;
        for (expired_in, expected_in) in [
            (3600i64, 3600i64),
            (now_secs + 3600, 3600i64),
            (now_ms + 3_600_000, 3600i64),
        ] {
            let body = json!({
                "status": "success",
                "access_token": "at-mm",
                "refresh_token": "rt-mm",
                "expired_in": expired_in,
                "resource_url": "https://api.minimaxi.com/anthropic"
            });
            match parse_poll_response(200, &body, now_ms).unwrap() {
                DeviceTokenPoll::Success(tokens) => {
                    assert_eq!(tokens.expires_in, expected_in);
                    assert_eq!(
                        tokens.resource_url.as_deref(),
                        Some("https://api.minimaxi.com/anthropic")
                    );
                }
                other => panic!("expected success, got {other:?}"),
            }
        }
    }

    #[test]
    fn refresh_maps_errors_to_relogin_or_network() {
        let relogin_err =
            parse_refresh_response(400, &json!({"error": "invalid_grant"}), 1_700_000_000_000)
                .unwrap_err();
        assert_eq!(relogin_err.code(), "SECRET_STORE");
        assert!(relogin_err.to_string().contains("MiniMax again"));

        let base_err = parse_refresh_response(
            200,
            &json!({"base_resp": {"status_code": 9, "status_msg": "denied"}}),
            1_700_000_000_000,
        )
        .unwrap_err();
        assert_eq!(base_err.code(), "SECRET_STORE");

        let server_err = parse_refresh_response(503, &json!({}), 1_700_000_000_000).unwrap_err();
        assert_eq!(server_err.code(), "NETWORK");

        let ok = parse_refresh_response(
            200,
            &json!({"status": "success", "access_token": "at-new", "expired_in": 3600}),
            1_700_000_000_000,
        )
        .unwrap();
        assert_eq!(ok.access_token, "at-new");
        assert!(ok.refresh_token.is_none());
    }
}
