//! Facebook Login for Business (Unified Login, ADR-0007).
use crate::graph::{
    GraphApi, GraphError,
    GraphMethod::{Get, Post},
    GraphRequest,
};
use serde::{Deserialize, de::DeserializeOwned};
use url::Url;

pub const SUBSCRIPTIONS: &str =
    "comments,messages,messaging_postbacks,messaging_referral,messaging_seen";

pub fn authorize(app: &str, config: &str, redirect: &str, state: &str) -> Url {
    Url::parse_with_params(
        "https://www.facebook.com/v27.0/dialog/oauth",
        [
            ("client_id", app),
            ("config_id", config),
            ("response_type", "code"),
            ("redirect_uri", redirect),
            ("state", state),
        ],
    )
    .expect("fixed authorization URL")
}

/// Only fixed diagnostic messages cross into logs. Graph may echo credentials
/// or personal data in an otherwise useful error description.
#[derive(Debug, thiserror::Error)]
#[error("{step}: {reason} (HTTP {status:?}, code {code:?}, subcode {subcode:?})")]
pub struct LoginFailure {
    step: &'static str,
    reason: &'static str,
    status: Option<u16>,
    code: Option<i64>,
    subcode: Option<i64>,
}

impl LoginFailure {
    fn new(step: &'static str, reason: &'static str) -> Self {
        Self {
            step,
            reason,
            status: None,
            code: None,
            subcode: None,
        }
    }

    fn graph(step: &'static str, error: GraphError) -> Self {
        let GraphError::Api {
            http_status,
            code,
            subcode,
            message,
            ..
        } = error
        else {
            return Self::new(step, "Graph transport failure");
        };
        let message = message.to_ascii_lowercase();
        let reason = match code {
            _ if message.contains("redirect_uri") || message.contains("redirect uri") => {
                "check redirect URI"
            }
            _ if message.contains("config_id") => "check login configuration ID",
            10 | 200..=299 => "check login configuration permissions",
            190 => "invalid access token",
            100 => "invalid request parameter",
            _ => "Graph rejected the request",
        };
        Self {
            step,
            reason,
            status: Some(http_status),
            code: Some(code),
            subcode,
        }
    }
}

const EXCHANGE: &str = "code exchange";
const BUSINESS: &str = "/me";
const ASSIGNED: &str = "assigned_instagram_accounts";
const SUBSCRIBE: &str = "subscribed_apps";

async fn call<T: DeserializeOwned>(
    api: &dyn GraphApi,
    step: &'static str,
    request: GraphRequest,
) -> Result<T, LoginFailure> {
    let body = api
        .call(request)
        .await
        .map_err(|e| LoginFailure::graph(step, e))?;
    serde_json::from_value(body).map_err(|_| LoginFailure::new(step, "invalid response"))
}

#[derive(Deserialize)]
struct Exchange {
    access_token: String,
}
#[derive(Deserialize)]
struct Business {
    client_business_id: String,
}
#[derive(Deserialize)]
struct Assigned {
    id: String,
    username: String,
}
#[derive(Deserialize)]
struct Page {
    data: Vec<Assigned>,
    paging: Option<Paging>,
}
#[derive(Deserialize)]
struct Paging {
    next: Option<String>,
    cursors: Option<Cursors>,
}
#[derive(Deserialize)]
struct Cursors {
    after: String,
}
#[derive(Deserialize)]
struct Profile {
    username: Option<String>,
    profile_picture_url: Option<String>,
}
#[derive(Deserialize)]
struct Subscription {
    success: bool,
}

pub struct InstagramAccount {
    pub id: String,
    pub username: String,
    pub picture: Option<String>,
}

pub struct Grant {
    pub business: String,
    pub token: String,
    pub accounts: Vec<InstagramAccount>,
}

pub async fn sign_in(
    api: &dyn GraphApi,
    app: &str,
    secret: &str,
    redirect: &str,
    code: &str,
) -> Result<Grant, LoginFailure> {
    let Exchange {
        access_token: token,
    } = call(
        api,
        EXCHANGE,
        GraphRequest::new(Get, "/oauth/access_token", "")
            .query("client_id", app)
            .query("client_secret", secret)
            .query("redirect_uri", redirect)
            .query("code", code),
    )
    .await?;
    if token.is_empty() {
        return Err(LoginFailure::new(EXCHANGE, "empty access token"));
    }
    let Business {
        client_business_id: business,
    } = call(
        api,
        BUSINESS,
        GraphRequest::new(Get, "/me", &token).query("fields", "client_business_id"),
    )
    .await?;
    if business.is_empty() {
        return Err(LoginFailure::new(BUSINESS, "missing business ID"));
    }
    let mut accounts = Vec::new();
    let mut after = None;
    let mut cursors = std::collections::HashSet::new();
    loop {
        let mut request = GraphRequest::new(Get, "/me/assigned_instagram_accounts", &token)
            .query("fields", "id,username");
        if let Some(cursor) = after {
            request = request.query("after", cursor);
        }
        let page: Page = call(api, ASSIGNED, request).await?;
        for Assigned { id, username } in page.data {
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return Err(LoginFailure::new(ASSIGNED, "invalid Instagram account ID"));
            }
            let profile: Profile = call(
                api,
                "profile picture",
                GraphRequest::new(Get, format!("/{id}"), &token)
                    .query("fields", "username,profile_picture_url"),
            )
            .await?;
            let subscription: Subscription = call(
                api,
                SUBSCRIBE,
                GraphRequest::new(Post, format!("/{id}/subscribed_apps"), &token)
                    .query("subscribed_fields", SUBSCRIPTIONS),
            )
            .await?;
            if !subscription.success {
                return Err(LoginFailure::new(SUBSCRIBE, "subscription failed"));
            }
            accounts.push(InstagramAccount {
                id,
                username: profile.username.unwrap_or(username),
                picture: profile.profile_picture_url,
            });
        }
        // Never follow a URL containing credentials. Rebuild on the fixed Graph origin.
        let Some(paging) = page.paging.filter(|p| p.next.is_some()) else {
            break;
        };
        let cursor = paging
            .cursors
            .ok_or_else(|| LoginFailure::new(ASSIGNED, "missing pagination cursor"))?
            .after;
        if !cursors.insert(cursor.clone()) {
            return Err(LoginFailure::new(ASSIGNED, "repeated pagination cursor"));
        }
        after = Some(cursor);
    }
    Ok(Grant {
        business,
        token,
        accounts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_identify_the_operation_without_echoing_graph_values() {
        let failure = LoginFailure::graph(
            SUBSCRIBE,
            GraphError::Api {
                usage: Default::default(),
                http_status: 400,
                code: 10,
                subcode: Some(123),
                message: "permission denied for sensitive-value".into(),
            },
        );
        let log = failure.to_string();
        for detail in ["subscribed_apps", "permissions", "400", "10", "123"] {
            assert!(log.contains(detail));
        }
        assert!(!log.contains("sensitive-value"));
        assert!(!format!("{failure:?}").contains("sensitive-value"));
    }
}
