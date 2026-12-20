use std::sync::Arc;

use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode},
};
use chrono::Duration;
use dmchat_api::{AppState, WebhookConfig, config::Secret};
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
    pub pool: PgPool,
    pub clock: FakeClock,
    pub graph: FakeGraph,
    router: Router,
    worker: WorkerContext,
}

/// A buffered HTTP response.
#[derive(Debug)]
pub struct TestResponse {
    pub status: StatusCode,
    pub body: Bytes,
}

impl TestResponse {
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
    /// Builds the app over `pool`, a migrated database (use
    /// `#[sqlx::test(migrator = "dmchat_db::MIGRATOR")]`), and schedules the
    /// periodic system jobs like the worker does at startup.
    pub async fn new(pool: PgPool) -> Self {
        let clock = FakeClock::new();
        let graph = FakeGraph::new();
        let router = dmchat_api::router(AppState {
            pool: pool.clone(),
            clock: Arc::new(clock.clone()),
            webhook: Arc::new(WebhookConfig {
                app_secret: Secret::new(APP_SECRET),
                verify_token: Secret::new(VERIFY_TOKEN),
            }),
        });
        let worker = WorkerContext {
            pool: pool.clone(),
            clock: Arc::new(clock.clone()),
            graph: Arc::new(graph.clone()),
        };
        dmchat_worker::schedule_system_jobs(&worker)
            .await
            .expect("schedule system jobs");
        Self {
            pool,
            clock,
            graph,
            router,
            worker,
        }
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
        let body = response
            .into_body()
            .collect()
            .await
            .expect("read response body")
            .to_bytes();
        TestResponse { status, body }
    }

    pub async fn get(&self, uri: &str) -> TestResponse {
        self.request(Request::get(uri).body(Body::empty()).unwrap())
            .await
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
        sqlx::query(
            "INSERT INTO channel_account (id, account_id, channel, external_id) VALUES ($1, $2, 'instagram', $3)",
        )
        .bind(seeded.channel_account_id)
        .bind(seeded.account_id)
        .bind(ig_account_id)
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
