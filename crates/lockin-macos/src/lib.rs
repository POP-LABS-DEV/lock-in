//! Lock-In v2 macOS enforcer daemon, IPC, window blocking, and packaging.
//!
//! Policy decisions stay in `lockin-policy`. This crate reports events and applies verdicts.

#![allow(
    clippy::assigning_clones,
    clippy::bool_to_int_with_if,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::collapsible_if,
    clippy::doc_markdown,
    clippy::elidable_lifetime_names,
    clippy::format_push_string,
    clippy::if_not_else,
    clippy::if_same_then_else,
    clippy::implicit_clone,
    clippy::implicit_hasher,
    clippy::manual_is_variant_and,
    clippy::items_after_statements,
    clippy::map_unwrap_or,
    clippy::match_same_arms,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::needless_bool,
    clippy::needless_pass_by_value,
    clippy::redundant_closure,
    clippy::result_large_err,
    clippy::single_char_pattern,
    clippy::struct_excessive_bools,
    clippy::struct_field_names,
    clippy::too_many_lines,
    clippy::uninlined_format_args,
    clippy::unnecessary_wraps,
    clippy::unused_async,
    clippy::unused_self,
    clippy::useless_conversion,
    dead_code
)]

pub mod apps;
pub mod browser;
pub mod companions;
pub mod dns;
pub mod hardening;
pub mod host;
pub mod ipc;
pub mod location;
pub mod net;
pub mod on_demand;
pub mod overlay;
pub mod paths;
pub mod power;
pub mod screen;
pub mod seed;
pub mod site_lists;
pub mod update;
pub mod usage;
pub mod window;
