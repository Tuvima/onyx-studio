//! Onyx Studio core: all logic lives here, with no Tauri dependency.

pub mod answer_format;
pub mod app;
pub mod autoconfig;
pub mod autotune;
pub mod bench;
pub mod catalog;
pub mod chat_stream;
pub mod chats;
pub mod connect;
pub mod control;
pub mod discover;
pub mod doctor;
pub mod download;
pub mod error;
pub mod hardware;
pub mod hf;
pub mod images;
pub mod instructions;
pub mod mcp;
pub mod manage;
pub mod media;
pub mod modelcare;
pub mod metrics;
pub mod pairqr;
pub mod pause;
pub mod paths;
pub mod plan;
pub mod power;
pub mod proc;
pub mod providers;
pub mod recommend;
pub mod release;
pub mod remote;
pub mod router;
pub mod runtime;
pub mod sandbox;
pub mod search;
pub mod speech;
pub mod secrets;
pub mod server;
pub mod servermode;
pub mod oshooks;
pub mod speedtest;
pub mod store;
pub mod tools;
pub mod uninstall;
pub mod update;

use serde::{Deserialize, Serialize};

pub use error::{ApiError, OnyxError, Result};

/// A progress update from a long job (install, download). Forwarded to the UI as `onyx://progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub job: String,
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub message: String,
}

impl Progress {
    /// Builds a progress update.
    pub fn new(job: &str, stage: &str, done: u64, total: u64, message: impl Into<String>) -> Self {
        Progress {
            job: job.into(),
            stage: stage.into(),
            done,
            total,
            message: message.into(),
        }
    }
}

/// Callback for progress updates.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);
