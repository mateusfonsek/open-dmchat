//! The Instagram channel (Instagram API with Unified Login, ADR-0007).
//!
//! - [`signature`]: `X-Hub-Signature-256` verification of webhook deliveries.
//! - [`webhook`]: splitting a delivery into per-account entries.
//! - [`graph`]: the [`graph::GraphApi`] trait every Graph API call goes
//!   through, and its HTTP implementation. Tests replace it with a fake.
//! - [`send`]: messages and private replies; [`media`]: the post picker;
//!   [`profile`]: the follow status of a contact.

pub mod graph;
pub mod login;
pub mod media;
pub mod profile;
pub mod send;
pub mod signature;
pub mod webhook;
