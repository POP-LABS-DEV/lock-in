//! Drafts editor rule data, and serves the blind relay.
//! Classification of an unrecognized app belongs beside [`author`] in this process, not in a second server.

#![allow(clippy::missing_errors_doc, clippy::wildcard_imports)]

pub mod allow;
mod assist;
pub mod author;
pub mod author_api;
mod check;
pub mod classify;
mod dsl_bridge;
mod fake;
pub mod llm;
pub mod relay;
mod repair;
