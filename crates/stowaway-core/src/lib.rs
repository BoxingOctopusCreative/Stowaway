//! Platform-independent core of Stowaway, a macOS menu bar manager.
//!
//! Everything here is plain Rust with no AppKit, so it can be unit-tested on
//! any platform. The `stowaway-app` crate provides the macOS side: status
//! items, Accessibility, events and windows.

pub mod automation;
pub mod config;
pub mod hotkey;
pub mod layout;
pub mod model;
pub mod profiles;
pub mod search;
pub mod triggers;
pub mod visibility;
