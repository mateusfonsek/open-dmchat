use std::sync::Arc;

use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode},
};
use chrono::Duration;
use dmchat_api::{AccessKey, AppState, WebhookConfig, config::Secret};
use dmchat_channel_instagram::signature;
use dmchat_db::raw_event::{self, RawEvent};
use dmchat_worker::{Handled, WorkerContext};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use crate::{APP_SECRET, FakeClock, FakeGraph, VERIFY_TOKEN};

/// Safety net against a handler that keeps rescheduling itself "now".
const MAX_DRAIN_ITERATIONS: usize = 1_000;

/// The API router and the worker over one fresh database.
pub struct TestApp {
    /// Pool of the runtime role, like the api and worker.
    pub pool: PgPool,
    /// Pool of the migrator role, owner of the schema: only for tests that
    /// inject faults by changing the schema.
    pub migrator: PgPool,
    pub clock: FakeClock,
    pub graph: FakeGraph,
    state: AppState,
    router: Router,
    worker: WorkerContext,
}

/// A buffered HTTP response.
#[derive(Debug)]
pub struct TestResponse {
    pub status: StatusCode,
    pub body: Bytes,
    pub headers: axum::http::HeaderMap,
}

impl TestResponse {
    pub fn cookie(&self, name: &str) -> String {
        self.headers
            .get_all("set-cookie")
            .iter()
            .map(|h| h.to_str().unwrap().split(';').next().unwrap())
            .find(|v| v.starts_with(&format!("{name}=")))
            .unwrap()
            .to_owned()
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.body.to_vec()).expect("response body is UTF-8")
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("response body is JSON")
    }
}

/// An Account with one connected Instagram account.
#[derive(Debug, Clone, Copy)]
pub struct SeededAccount {
    pub account_id: Uuid,
    pub channel_account_id: Uuid,
}

impl TestApp {
    /// Builds the app over the database of `pool`, migrated by the migrator
    /// role (use `#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]`), and
    /// schedules the periodic system jobs like the worker does at startup.
    /// The API, the worker and [`TestApp::pool`] connect as the runtime role,
    /// as in production.
    pub async fn new(pool: PgPool) -> Self {
        let migrator = pool;
        let pool = dmchat_db::testing::runtime_pool(&migrator).await;
        let clock = FakeClock::new();
        let graph = FakeGraph::new();
        let state = AppState {
            pool: pool.clone(),
            clock: Arc::new(clock.clone()),
            graph: Arc::new(graph.clone()),
            login: Arc::new(dmchat_api::config::LoginConfig {
                app_id: "test-app".into(),
                config_id: "test-config".into(),
                callback: "https://example.com/api/auth/callback".into(),
                secure: true,
                key: dmchat_db::token::TokenKey::new([42; 32]),
            }),
            webhook: Arc::new(WebhookConfig {
                app_secret: Secret::new(APP_SECRET),
                verify_token: Secret::new(VERIFY_TOKEN),
            }),
            access_key: None,
        };
        let worker = WorkerContext {
            choose_reply: |variants| variants.last(),
            send_burst: dmchat_worker::config::DEFAULT_SEND_BURST,
            send_interval: dmchat_worker::config::DEFAULT_SEND_INTERVAL,
            throttle_budget: dmchat_worker::config::DEFAULT_THROTTLE_BUDGET,
            pool: pool.clone(),
            clock: Arc::new(clock.clone()),
            graph: Arc::new(graph.clone()),
            token_key: dmchat_db::token::TokenKey::new([42; 32]),
        };
        dmchat_api::seed_templates(&pool)
            .await
            .expect("seed templates");
        dmchat_worker::schedule_system_jobs(&worker)
            .await
            .expect("schedule system jobs");
        Self {
            pool,
            migrator,
            clock,
            graph,
            router: dmchat_api::router(state.clone()),
            state,
            worker,
        }
    }

    /// Puts the API behind an access key, like a restart with that setting.
    /// Tests run without one unless they ask for it.
    pub fn with_access_key(mut self, key: &str) -> Self {
        self.state.access_key = AccessKey::from_settings(Some(key.into()), None).unwrap();
        self.router = dmchat_api::router(self.state.clone());
        self
    }

    // ---- HTTP ---------------------------------------------------------

    /// Sends a request through the API router.
    pub async fn request(&self, request: Request<Body>) -> TestResponse {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("router is infallible");
        let status = response.status();
        let headers = response.headers().clone();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("read response body")
            .to_bytes();
        TestResponse {
            status,
            body,
            headers,
        }
    }

    pub async fn get(&self, uri: &str) -> TestResponse {
        self.request(Request::get(uri).body(Body::empty()).unwrap())
            .await
    }

    pub async fn with_cookie(&self, method: &str, uri: &str, cookie: &str) -> TestResponse {
        self.request(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    /// Sends `body` as JSON with the session `cookie`.
    pub async fn send_json(
        &self,
        method: &str,
        uri: &str,
        cookie: &str,
        body: &Value,
    ) -> TestResponse {
        self.request(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(body).unwrap()))
                .unwrap(),
        )
        .await
    }

    /// Signs in with one Instagram account and returns the session cookie
    /// and the Account id.
    pub async fn sign_in_account(&self, business: &str, ig_account_id: &str) -> (String, Uuid) {
        let cookie = self.sign_in(business, &[ig_account_id]).await;
        let accounts = self
            .with_cookie("GET", "/api/accounts", &cookie)
            .await
            .json();
        let id = accounts
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["username"] == format!("sample_{ig_account_id}"))
            .expect("signed-in Account")["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        (cookie, id)
    }

    pub async fn start_sign_in(&self) -> (String, String) {
        let start = self.get("/api/auth/start").await;
        let url = url::Url::parse(start.headers["location"].to_str().unwrap()).unwrap();
        assert_eq!(url.host_str(), Some("www.facebook.com"));
        let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query["config_id"], "test-config");
        assert_eq!(
            query["redirect_uri"],
            "https://example.com/api/auth/callback"
        );
        (
            format!("/api/auth/callback?code=test-code&state={}", query["state"]),
            start.cookie("oauth"),
        )
    }

    /// Script the full sign-in and return the opaque session cookie.
    pub async fn sign_in(&self, business: &str, ids: &[&str]) -> String {
        use dmchat_channel_instagram::graph::GraphMethod::{Get, Post};
        use serde_json::json;
        let data: Vec<_> = ids
            .iter()
            .map(|id| json!({"id":id,"username":format!("sample_{id}")}))
            .collect();
        self.graph
            .respond(
                Get,
                "/oauth/access_token",
                json!({"access_token":"synthetic-grant"}),
            )
            .respond(Get, "/me", json!({"client_business_id":business}))
            .respond(Get, "/me/assigned_instagram_accounts", json!({"data":data}));
        for id in ids {
            self.graph.respond(Get,&format!("/{id}"),json!({"username":format!("sample_{id}"),"profile_picture_url":format!("https://example.com/{id}.jpg")}))
                .respond(Post,&format!("/{id}/subscribed_apps"),json!({"success":true}));
        }
        let (uri, cookie) = self.start_sign_in().await;
        let response = self.with_cookie("GET", &uri, &cookie).await;
        assert_eq!(response.status, 303);
        assert_eq!(response.headers["location"], "/");
        assert!(!format!("{response:?}").contains("synthetic-grant"));
        let header = response.headers["set-cookie"].to_str().unwrap();
        for flag in ["Secure", "HttpOnly", "SameSite=Lax"] {
            assert!(header.contains(flag));
        }
        response.cookie("session")
    }

    /// Posts a webhook delivery signed with [`APP_SECRET`].
    pub async fn post_webhook(&self, payload: &Value) -> TestResponse {
        let body = serde_json::to_vec(payload).unwrap();
        let signature = Self::sign(&body);
        self.post_webhook_raw(body, Some(&signature)).await
    }

    /// Posts raw bytes with an arbitrary `X-Hub-Signature-256` (or none).
    pub async fn post_webhook_raw(&self, body: Vec<u8>, signature: Option<&str>) -> TestResponse {
        let mut request =
            Request::post("/webhooks/instagram").header("content-type", "application/json");
        if let Some(signature) = signature {
            request = request.header(signature::SIGNATURE_HEADER, signature);
        }
        self.request(request.body(Body::from(body)).unwrap()).await
    }

    /// The `X-Hub-Signature-256` value Meta would send for `body`.
    pub fn sign(body: &[u8]) -> String {
        signature::sign(APP_SECRET.as_bytes(), body)
    }

    // ---- Worker and time ---------------------------------------------

    /// Runs the worker until no job is ready at the current fake time and
    /// returns what it handled, in order.
    pub async fn drain_jobs(&self) -> Vec<Handled> {
        let mut handled = Vec::new();
        for _ in 0..MAX_DRAIN_ITERATIONS {
            match dmchat_worker::run_once(&self.worker)
                .await
                .expect("worker run")
            {
                Some(job) => handled.push(job),
                None => return handled,
            }
        }
        panic!("job queue did not drain after {MAX_DRAIN_ITERATIONS} jobs: {handled:#?}");
    }

    /// Use strict spacing in scenarios that need a pending second send.
    pub fn without_send_burst(mut self) -> Self {
        self.worker.send_burst = std::num::NonZeroU16::MIN;
        self
    }

    /// The worker context, e.g. to call worker functions directly.
    pub fn worker_context(&self) -> WorkerContext {
        self.worker.clone()
    }

    /// Current fake time.
    pub fn clock_now(&self) -> chrono::DateTime<chrono::Utc> {
        dmchat_jobs::Clock::now(&self.clock)
    }

    /// Moves the fake clock forward (then call [`drain_jobs`](Self::drain_jobs)
    /// to run what became due).
    pub fn advance(&self, by: Duration) {
        self.clock.advance(by);
    }

    // ---- Data ---------------------------------------------------------

    /// Creates an active Account connected to Instagram account `ig_account_id`.
    pub async fn seed_instagram_account(&self, ig_account_id: &str) -> SeededAccount {
        let seeded = SeededAccount {
            account_id: Uuid::new_v4(),
            channel_account_id: Uuid::new_v4(),
        };
        let mut tx = dmchat_db::account::begin(&self.pool, seeded.account_id)
            .await
            .unwrap();
        sqlx::query("INSERT INTO account (id) VALUES ($1)")
            .bind(seeded.account_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        let business = format!("seed-{ig_account_id}");
        let encrypted = dmchat_db::token::TokenKey::new([42; 32])
            .encrypt(&business, "synthetic-grant")
            .unwrap();
        let connection = Uuid::new_v4();
        sqlx::query("INSERT INTO business_connection (id,client_business_id,encrypted_token,status) VALUES ($1,$2,$3,'ok')")
            .bind(connection).bind(business).bind(encrypted).execute(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO channel_account (id, account_id, channel, external_id, username, business_connection_id, subscribed_at)
             VALUES ($1, $2, 'instagram', $3, $4, $5, $6)",
        )
        .bind(seeded.channel_account_id)
        .bind(seeded.account_id)
        .bind(ig_account_id)
        .bind(format!("sample_{ig_account_id}")).bind(connection).bind(self.clock_now())
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        seeded
    }

    /// Marks an Account as disconnected.
    pub async fn disconnect_account(&self, account_id: Uuid) {
        let mut tx = dmchat_db::account::begin(&self.pool, account_id)
            .await
            .unwrap();
        sqlx::query("UPDATE account SET status = 'disconnected' WHERE id = $1")
            .bind(account_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    /// Every stored webhook delivery, oldest first.
    pub async fn raw_events(&self) -> Vec<RawEvent> {
        raw_event::list(&self.pool).await.unwrap()
    }
}
