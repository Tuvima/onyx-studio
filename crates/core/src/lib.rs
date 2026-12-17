//! Onyx Studio core: all logic lives here, with no Tauri dependency.

pub mod app;
pub mod error;
pub mod paths;
pub mod store;

pub use error::{ApiError, OnyxError, Result};
