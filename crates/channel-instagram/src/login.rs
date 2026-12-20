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

fn malformed() -> GraphError {
    GraphError::Transport("invalid sign-in response".into())
}
async fn call<T: DeserializeOwned>(
    api: &dyn GraphApi,
    request: GraphRequest,
) -> Result<T, GraphError> {
    serde_json::from_value(api.call(request).await?).map_err(|_| malformed())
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
) -> Result<Grant, GraphError> {
    let Exchange {
        access_token: token,
    } = call(
        api,
        GraphRequest::new(Get, "/oauth/access_token", "")
            .query("client_id", app)
            .query("client_secret", secret)
            .query("redirect_uri", redirect)
            .query("code", code),
    )
    .await?;
    if token.is_empty() {
        return Err(malformed());
    }
    let Business {
        client_business_id: business,
    } = call(
        api,
        GraphRequest::new(Get, "/me", &token).query("fields", "client_business_id"),
    )
    .await?;
    if business.is_empty() {
        return Err(malformed());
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
        let page: Page = call(api, request).await?;
        for Assigned { id, username } in page.data {
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return Err(malformed());
            }
            let profile: Profile = call(
                api,
                GraphRequest::new(Get, format!("/{id}"), &token)
                    .query("fields", "username,profile_picture_url"),
            )
            .await?;
            let subscription: Subscription = call(
                api,
                GraphRequest::new(Post, format!("/{id}/subscribed_apps"), &token)
                    .query("subscribed_fields", SUBSCRIPTIONS),
            )
            .await?;
            if !subscription.success {
                return Err(malformed());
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
        let cursor = paging.cursors.ok_or_else(malformed)?.after;
        if !cursors.insert(cursor.clone()) {
            return Err(malformed());
        }
        after = Some(cursor);
    }
    Ok(Grant {
        business,
        token,
        accounts,
    })
}
