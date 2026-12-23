//! Test harness for the primary test seam (see `docs/testing.md`).
//!
//! A [`TestApp`] wires the real API router and the real worker to a fresh
//! Postgres database, a [`FakeClock`] and a [`FakeGraph`]:
//!
//! ```ignore
//! #[sqlx::test(migrator = "dmchat_db::MIGRATOR")]
//! async fn example(pool: sqlx::PgPool) {
//!     let app = TestApp::new(pool).await;
//!     let ig = app.seed_instagram_account("1000").await;
//!     let res = app.post_webhook(&fixtures::comment("1000", "c1", "link")).await;
//!     assert_eq!(res.status, 200);
//!     app.drain_jobs().await;
//! }
//! ```
//!
//! End-to-end tests live in this crate's `tests/` directory.

mod app;
mod clock;
pub mod fixtures;
mod graph;

pub use app::{SeededAccount, TestApp, TestResponse};
pub use clock::FakeClock;
pub use graph::{FakeGraph, Hold, graph_error, throttled};

/// `META_APP_SECRET` of the test app; webhooks are signed with it.
pub const APP_SECRET: &str = "test-app-secret";
/// `WEBHOOK_VERIFY_TOKEN` of the test app.
pub const VERIFY_TOKEN: &str = "test-verify-token";
