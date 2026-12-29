//! atrain core library.
//!
//! Layers (see `doc/plan.md`): model, ids, staging, seal, archive (shards),
//! catalogs, query, redaction, git. This crate never depends on the CLI or
//! TUI crates.

pub mod adapter;
#[cfg(feature = "native")]
pub mod annotations;
pub mod antigravity;
pub mod archive;
#[cfg(feature = "native")]
pub mod atif;
pub mod canonical;
pub mod catalog;
pub mod chunks;
pub mod claude;
pub mod codex;
#[cfg(feature = "native")]
pub mod compact;
pub mod config;
pub mod deepseek;
pub mod diff;
#[cfg(feature = "native")]
pub mod doctor;
pub mod error;
pub mod export;
pub mod git;
pub mod ids;
pub mod ingest;
#[cfg(feature = "native")]
pub mod links;
#[cfg(feature = "native")]
pub mod listing;
pub mod media;
pub mod model;
#[cfg(feature = "native")]
pub mod opencode;
#[cfg(feature = "native")]
pub mod opencode_map;
pub mod pi;
#[cfg(feature = "native")]
pub mod pipeline;
pub mod progress;
pub mod project;
#[cfg(feature = "native")]
pub mod query;
#[cfg(feature = "native")]
pub mod recent;
#[cfg(feature = "native")]
pub mod redact;
#[cfg(feature = "native")]
pub mod repair;
#[cfg(feature = "native")]
pub mod rollup;
pub mod save;
pub mod seal;
#[cfg(feature = "native")]
pub mod search;
pub mod staging;
#[cfg(feature = "native")]
pub mod status;
pub mod util;

pub use error::{Error, Result};
