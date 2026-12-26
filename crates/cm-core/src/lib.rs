//! GUI-independent domain models, storage, imports, CLI presets, and Git HEAD lookup.

#![doc = include_str!("../README.md")]

pub mod db;
pub(crate) mod atomic_file;
pub mod error;
pub mod git_head;
pub mod health;
pub mod import_v1;
pub mod linked_dirs;
pub mod model;
pub mod presets;
pub mod settings;
pub mod snippets;
pub mod workspace_session;

pub use error::{CoreError, Result};
