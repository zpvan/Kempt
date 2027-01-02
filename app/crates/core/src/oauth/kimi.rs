use super::{DeviceTokenPoll, FlowGrant, OAuthClient, OAuthTokens, StartedFlow, OAUTH_SIGNIN_MSG};
use crate::error::AppError;
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;

pub const DEFAULT_KIMI_OAUTH_HOST_CN: &str = "https://auth.kimi.com";
pub const DEFAULT_KIMI_OAUTH_HOST_GLOBAL: &str = "https://auth.kimi.ai";
pub const DEFAULT_KIMI_OAUTH_CLIENT_ID: &str = "17e5f671-d194-4dfb-9706-5516cb48c098";

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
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
        resource_url: None,
    })
}

pub fn parse_device_authorization(
    status: u16,
    data: &Value,
) -> Result<DeviceAuthorization, AppError> {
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
    let verification_uri_complete = required("verification_uri_complete").ok_or_else(|| {
        AppError::Network("Device authorization missing verification_uri_complete".into())
    })?;
    Ok(DeviceAuthorization {
        device_code,
        user_code,
        verification_uri: data
            .get("verification_uri")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        verification_uri_complete,
        expires_in: data
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(300),
        interval: data
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .max(1),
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

    async fn post_form(
        &self,
        url: &str,
        params: &[(&str, &str)],
    ) -> Result<(u16, Value), AppError> {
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
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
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

impl ReqwestKimiOAuthClient {
    pub async fn request_device_authorization(
        &self,
        oauth_host: &str,
        client_id: &str,
    ) -> Result<DeviceAuthorization, AppError> {
        let url = format!(
            "{}/api/oauth/device_authorization",
            oauth_host.trim_end_matches('/')
        );
        let (status, data) = self.post_form(&url, &[("client_id", client_id)]).await?;
        parse_device_authorization(status, &data)
    }

    pub async fn poll_device_token(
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

    pub async fn refresh_access_token(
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

#[async_trait::async_trait]
impl OAuthClient for ReqwestKimiOAuthClient {
    async fn start_flow(&self, oauth_host: &str, client_id: &str) -> Result<StartedFlow, AppError> {
        let device = self
            .request_device_authorization(oauth_host, client_id)
            .await?;
        let verification_uri = if device.verification_uri_complete.is_empty() {
            device.verification_uri
        } else {
            device.verification_uri_complete
        };
        let flow = StartedFlow {
            grant: FlowGrant::Kimi {
                device_code: device.device_code,
            },
            user_code: device.user_code,
            verification_uri: verification_uri,
            expires_at_ms: Utc::now().timestamp_millis() + device.expires_in as i64 * 1000,
            interval_secs: device.interval.max(1),
        };
        Ok(flow)
    }

    async fn poll_flow(
        &self,
        oauth_host: &str,
        client_id: &str,
        grant: &FlowGrant,
    ) -> Result<DeviceTokenPoll, AppError> {
        match grant {
            FlowGrant::Kimi { device_code } => {
                self.poll_device_token(oauth_host, client_id, device_code)
                    .await
            }
            _ => Err(AppError::Validation(
                "OAuth grant does not match Kimi".into(),
            )),
        }
    }

    async fn refresh_token(
        &self,
        oauth_host: &str,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<OAuthTokens, AppError> {
        self.refresh_access_token(oauth_host, client_id, refresh_token)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let pending = json!({"error": "authorization_pending"});
        assert_eq!(
            parse_token_poll(400, &pending).unwrap(),
            DeviceTokenPoll::Pending { slow_down: false }
        );
        let slow = json!({"error": "slow_down"});
        assert_eq!(
            parse_token_poll(400, &slow).unwrap(),
            DeviceTokenPoll::Pending { slow_down: true }
        );
        let denied = json!({"error": "access_denied"});
        assert_eq!(
            parse_token_poll(400, &denied).unwrap(),
            DeviceTokenPoll::Denied
        );
        let expired = json!({"error": "expired_token"});
        assert_eq!(
            parse_token_poll(400, &expired).unwrap(),
            DeviceTokenPoll::Expired
        );
        let body = json!({
            "access_token": "at",
            "refresh_token": "rt",
            "expires_in": 3600,
            "token_type": "Bearer"
        });
        let success = parse_token_poll(200, &body).unwrap();
        assert!(matches!(success, DeviceTokenPoll::Success(_)));
    }

    #[test]
    fn refresh_parser_classifies_auth_failures_for_relogin() {
        let invalid = json!({"error": "invalid_grant"});
        let invalid_grant = parse_token_refresh(400, &invalid).unwrap_err();
        assert_eq!(invalid_grant.code(), "SECRET_STORE");
        assert!(invalid_grant.to_string().contains("sign in with Kimi"));

        let server_error = parse_token_refresh(503, &json!({})).unwrap_err();
        assert_eq!(server_error.code(), "NETWORK");
    }
}
