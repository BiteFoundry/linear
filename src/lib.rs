//! Core library for `BiteFoundry/linear` (`linear-cli`).
//!
//! Provides hardened Linear authentication (`lin_api_` raw key + OAuth 2.0 PKCE),
//! rate-limit-aware GraphQL client, offline SQLite WAL + FTS5 storage, 2-lane delta sync,
//! single-instance IPC daemon wrapper, and a deterministic zero-login `--demo` workspace fixture.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod auth;
pub mod config;
pub mod daemon;
pub mod demo;
pub mod linear;
pub mod models;
pub mod storage;
pub mod sync;
