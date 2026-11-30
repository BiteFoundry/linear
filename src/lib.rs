//! Core library for `BiteFoundry/linear` (`linear-cli`).
//!
//! Provides hardened Linear authentication (`lin_api_` raw key + OAuth 2.0 PKCE),
//! rate-limit-aware GraphQL client, offline SQLite WAL + FTS5 storage, 2-lane delta sync,
//! single-instance IPC daemon wrapper, full CLI, hardened local HTTP API (`:8794`),
//! 20 safe stdio MCP tools, and a deterministic zero-login `--demo` workspace fixture.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod auth;
pub mod cli;
pub mod config;
pub mod daemon;
pub mod demo;
pub mod linear;
pub mod mcp;
pub mod models;
pub mod serve;
pub mod service;
pub mod storage;
pub mod sync;
pub mod tui;
pub mod ui;
pub mod updater;
