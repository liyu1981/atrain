//! atrain core library.
//!
//! Layers (see `doc/plan.md`): model, ids, staging, seal, archive (shards),
//! catalogs, query, redaction, git. This crate never depends on the CLI or
//! TUI crates.

pub mod adapter;
pub mod annotations;
pub mod archive;
pub mod canonical;
pub mod catalog;
pub mod chunks;
pub mod config;
pub mod diff;
pub mod doctor;
pub mod error;
pub mod export;
pub mod git;
pub mod ids;
pub mod ingest;
pub mod listing;
pub mod media;
pub mod model;
pub mod opencode;
pub mod opencode_map;
pub mod pi;
pub mod pipeline;
pub mod progress;
pub mod query;
pub mod redact;
pub mod repair;
pub mod rollup;
pub mod save;
pub mod seal;
pub mod search;
pub mod staging;
pub mod status;
pub mod util;

pub use error::{Error, Result};
