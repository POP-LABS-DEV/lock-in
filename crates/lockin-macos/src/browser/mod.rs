//! Browser native-messaging hub and identity.

pub mod install;
pub mod native_host;
pub mod network_control;
pub mod unmanaged;

pub use native_host::{BrowserHub, resolve_browser_app_id};
