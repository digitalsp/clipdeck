//! ClipDeck のプラットフォーム非依存部分（データモデル、分類、永続化、IPC プロトコル、設定）
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod classify;
pub mod config;
pub mod error;
pub mod expressions;
pub mod model;
pub mod paths;
pub mod privacy;
pub mod protocol;
pub mod store;

pub use error::{Error, Result};
