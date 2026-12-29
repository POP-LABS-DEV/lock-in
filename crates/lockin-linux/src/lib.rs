//! Lock-In v2 Linux Desktop Enforcer Daemon, hardening, IPC, and companion services.
//!
//! Shares `lockin-policy`, `lockin-runtime`, `lockin-sync`, `lockin-ffi`, `lockin-netcore`,
//! and `lockin-netlinux` directly with Android so policy semantics and sync never drift.

#![allow(
    clippy::assigning_clones,
    clippy::bool_to_int_with_if,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::collapsible_if,
    clippy::doc_markdown,
    clippy::elidable_lifetime_names,
    clippy::format_push_string,
    clippy::if_not_else,
    clippy::implicit_hasher,
    clippy::map_unwrap_or,
    clippy::match_same_arms,
    clippy::must_use_candidate,
    clippy::redundant_closure,
    clippy::single_char_pattern,
    clippy::struct_excessive_bools,
    clippy::too_many_lines
)]

pub mod browser;
pub mod companions;
pub mod device_auth;
mod download;
mod grab;
pub mod hardening;
pub mod ipc;
pub mod location;
pub mod net_controller;
pub mod on_demand;
pub mod paths;
pub mod safe_fs;
pub mod screen;
mod screen_pace;
pub mod site_lists;
pub mod sys_native;
pub mod update;
pub mod window;
