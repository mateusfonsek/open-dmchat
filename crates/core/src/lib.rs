//! Pure domain core of DMChat: keyword matching, triggers, the routing policy
//! and the channel messaging policy.
//!
//! This crate performs no I/O and depends on no channel crate (ADR-0011).

pub mod keyword;
pub mod messaging;
pub mod route;
pub mod trigger;
