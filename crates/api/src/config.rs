//! Configuration from environment variables (documented in `.env.example`).

use std::{fmt, net::SocketAddr};

use anyhow::{Context, Result};

/// A configuration value that must never be logged.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// The installation's access key (ADR-0016).
#[derive(Debug, Clone)]
pub struct AccessKey(Secret);

impl AccessKey {
    /// Long enough that guessing is pointless, so attempts need no limit.
    pub const MIN_CHARS: usize = 32;

    /// Reads `ACCESS_KEY` and `ACCESS_KEY_REQUIRED`. `None` only when the key
    /// was turned off explicitly: anything unclear is an error, never open.
    pub fn from_settings(key: Option<String>, required: Option<String>) -> Result<Option<Self>> {
        let required = match required.as_deref().map(str::trim) {
            None => true,
            Some(value) => value
                .parse()
                .context("ACCESS_KEY_REQUIRED must be true or false")?,
        };
        if !required {
            return Ok(None);
        }
        let key = key.unwrap_or_default().trim().to_owned();
        anyhow::ensure!(
            key.chars().count() >= Self::MIN_CHARS,
            "ACCESS_KEY is missing or has fewer than {} characters. Set it to a random \
             value, such as the output of `openssl rand -hex 32`. DMChat asks for it before \
             anything else. To let anyone who has the address in, set ACCESS_KEY_REQUIRED=false",
            Self::MIN_CHARS
        );
        Ok(Some(Self(Secret::new(key))))
    }

    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

/// Meta webhook settings (ADR-0006: one Meta app per deployment).
#[derive(Debug, Clone)]
pub struct WebhookConfig {
    /// `META_APP_SECRET`: key of the `X-Hub-Signature-256` HMAC.
    pub app_secret: Secret,
    /// `WEBHOOK_VERIFY_TOKEN`: token Meta echoes in the verification handshake.
    pub verify_token: Secret,
}

#[derive(Clone)]
pub struct LoginConfig {
    pub app_id: String,
    pub config_id: String,
    pub callback: String,
    pub secure: bool,
    pub key: dmchat_db::token::TokenKey,
}

impl LoginConfig {
    fn from_env() -> Result<Self> {
        let origin = url::Url::parse(&required("PUBLIC_URL")?)?;
        let secure = optional("COOKIE_SECURE")
            .unwrap_or_else(|| "true".into())
            .parse::<bool>()?;
        let local = matches!(origin.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        anyhow::ensure!(
            (secure && origin.scheme() == "https")
                || (!secure && origin.scheme() == "http" && local),
            "Use HTTPS with Secure cookies or local HTTP with COOKIE_SECURE=false"
        );
        let mut key = [0; 32];
        hex::decode_to_slice(required("TOKEN_ENCRYPTION_KEY")?, &mut key)
            .context("TOKEN_ENCRYPTION_KEY requires 32 hex-encoded bytes")?;
        Ok(Self {
            app_id: required("META_APP_ID")?,
            config_id: required("META_LOGIN_CONFIG_ID")?,
            callback: origin.join("/api/auth/callback")?.into(),
            secure,
            key: dmchat_db::token::TokenKey::new(key),
        })
    }
}

#[derive(Clone)]
pub struct ApiConfig {
    /// `DATABASE_URL`.
    pub database_url: Secret,
    /// `API_BIND_ADDR`, default `0.0.0.0:8080`.
    pub bind_addr: SocketAddr,
    pub webhook: WebhookConfig,
    pub login: LoginConfig,
    pub access_key: Option<AccessKey>,
}

impl ApiConfig {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            access_key: AccessKey::from_settings(
                optional("ACCESS_KEY"),
                optional("ACCESS_KEY_REQUIRED"),
            )?,
            login: LoginConfig::from_env()?,
            database_url: Secret::new(required("DATABASE_URL")?),
            bind_addr: optional("API_BIND_ADDR")
                .unwrap_or_else(|| "0.0.0.0:8080".to_owned())
                .parse()
                .context("API_BIND_ADDR must be an address like 0.0.0.0:8080")?,
            webhook: WebhookConfig {
                app_secret: Secret::new(required("META_APP_SECRET")?),
                verify_token: Secret::new(required("WEBHOOK_VERIFY_TOKEN")?),
            },
        })
    }
}

/// `MIGRATION_DATABASE_URL`: the migrator role, owner of the schema. Only
/// the `migrate` command reads it.
pub fn migration_database_url() -> Result<Secret> {
    required("MIGRATION_DATABASE_URL").map(Secret::new)
}

fn required(name: &str) -> Result<String> {
    optional(name).with_context(|| format!("environment variable {name} is required"))
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn read(key: Option<&str>, required: Option<&str>) -> Result<Option<String>> {
        AccessKey::from_settings(key.map(Into::into), required.map(Into::into))
            .map(|key| key.map(|key| key.expose().to_owned()))
    }

    #[test]
    fn the_access_key_is_required_unless_turned_off() {
        for required in [None, Some("true")] {
            assert_eq!(read(Some(KEY), required).unwrap().unwrap(), KEY);
            for key in [None, Some(""), Some(&KEY[1..])] {
                let error = read(key, required).unwrap_err().to_string();
                assert!(error.contains("openssl rand -hex 32"), "{error}");
            }
        }
        for key in [None, Some(KEY), Some("false")] {
            assert_eq!(read(key, Some("false")).unwrap(), None);
        }
    }

    #[test]
    fn an_unclear_access_setting_never_opens_the_installation() {
        for required in ["no", "0", "False", "off"] {
            assert!(read(Some(KEY), Some(required)).is_err(), "{required}");
        }
    }

    #[test]
    fn the_access_key_is_not_printed_nor_repeated_in_errors() {
        let key = AccessKey::from_settings(Some(KEY.into()), None).unwrap();
        assert!(!format!("{key:?}").contains(KEY));
        let error = read(Some("too-short-value"), None).unwrap_err();
        assert!(!format!("{error:#}").contains("too-short-value"));
    }
}
