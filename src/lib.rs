//! Repoctl library root.
//!
//! The crate is organized around the contract defined in `model`, `error`, and
//! `config::schema`. Every command in `cli` delegates to `commands`, which
//! composes the layers below.

pub mod adapters;
pub mod agent;
pub mod cli;
pub mod commands;
pub mod config;
pub mod error;
pub mod execution;
pub mod git;
pub mod kaizen;
pub mod model;
pub mod policy;
pub mod project;
pub mod report;

pub use error::{
    Diagnostic, ErrorClass, RepoctlError, Result, Severity, EXIT_CANCELLED, EXIT_CONFIG,
    EXIT_INTERNAL, EXIT_OK, EXIT_POLICY, EXIT_TOOL_EXECUTION, EXIT_TOOL_MISSING,
};
pub use model::*;
