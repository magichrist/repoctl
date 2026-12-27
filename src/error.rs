//! Stable error classes, diagnostics, and exit codes.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const EXIT_OK: i32 = 0;
pub const EXIT_POLICY: i32 = 1;
pub const EXIT_CONFIG: i32 = 2;
pub const EXIT_TOOL_MISSING: i32 = 3;
pub const EXIT_TOOL_EXECUTION: i32 = 4;
pub const EXIT_INTERNAL: i32 = 5;
pub const EXIT_CANCELLED: i32 = 130;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    Configuration,
    MissingTool,
    UnsupportedProject,
    ToolFailure,
    PolicyViolation,
    Internal,
    Cancellation,
}

impl ErrorClass {
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Configuration | Self::UnsupportedProject => EXIT_CONFIG,
            Self::MissingTool => EXIT_TOOL_MISSING,
            Self::ToolFailure => EXIT_TOOL_EXECUTION,
            Self::PolicyViolation => EXIT_POLICY,
            Self::Internal => EXIT_INTERNAL,
            Self::Cancellation => EXIT_CANCELLED,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Configuration => "configuration",
            Self::MissingTool => "missing_tool",
            Self::UnsupportedProject => "unsupported_project",
            Self::ToolFailure => "tool_failure",
            Self::PolicyViolation => "policy_violation",
            Self::Internal => "internal",
            Self::Cancellation => "cancellation",
        }
    }
}

impl std::fmt::Display for ErrorClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Info => "info",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A normalized, machine-readable diagnostic emitted by any layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Stable identifier such as `CFG001`, `TOOL003`, `KZN012`.
    pub id: String,
    pub class: ErrorClass,
    pub severity: Severity,
    pub message: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub rule_id: Option<String>,
    pub rationale: Option<String>,
    pub remediation: Option<String>,
    pub baseline_status: Option<crate::model::BaselineStatus>,
    pub skipped: bool,
    pub tool: Option<String>,
}

impl Diagnostic {
    pub fn error(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            class: ErrorClass::ToolFailure,
            severity: Severity::High,
            message: message.into(),
            path: None,
            line: None,
            rule_id: None,
            rationale: None,
            remediation: None,
            baseline_status: None,
            skipped: false,
            tool: None,
        }
    }

    pub fn config(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            class: ErrorClass::Configuration,
            severity: Severity::High,
            message: message.into(),
            path: None,
            line: None,
            rule_id: None,
            rationale: None,
            remediation: None,
            baseline_status: None,
            skipped: false,
            tool: None,
        }
    }

    pub fn policy(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            class: ErrorClass::PolicyViolation,
            severity: Severity::High,
            message: message.into(),
            path: None,
            line: None,
            rule_id: None,
            rationale: None,
            remediation: None,
            baseline_status: None,
            skipped: false,
            tool: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into());
        self
    }
}

#[derive(Debug, Error)]
pub enum RepoctlError {
    #[error("configuration error: {0}")]
    Configuration(String),
    #[error("required tool missing: {0}")]
    MissingTool(String),
    #[error("unsupported project: {0}")]
    UnsupportedProject(String),
    #[error("tool execution failed: {0}")]
    ToolFailure(String),
    #[error("policy violation: {0}")]
    PolicyViolation(String),
    #[error("internal error: {0}")]
    Internal(String),
    #[error("interrupted")]
    Cancellation,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl RepoctlError {
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Configuration(_) => ErrorClass::Configuration,
            Self::MissingTool(_) => ErrorClass::MissingTool,
            Self::UnsupportedProject(_) => ErrorClass::UnsupportedProject,
            Self::ToolFailure(_) => ErrorClass::ToolFailure,
            Self::PolicyViolation(_) => ErrorClass::PolicyViolation,
            Self::Internal(_) => ErrorClass::Internal,
            Self::Cancellation => ErrorClass::Cancellation,
            Self::Io(_) => ErrorClass::Internal,
        }
    }

    pub fn exit_code(&self) -> i32 {
        self.class().exit_code()
    }

    pub fn to_diagnostic(&self, id: &str) -> Diagnostic {
        let class = self.class();
        Diagnostic {
            id: id.to_string(),
            class,
            severity: if class == ErrorClass::Configuration {
                Severity::High
            } else {
                Severity::Critical
            },
            message: self.to_string(),
            path: None,
            line: None,
            rule_id: None,
            rationale: None,
            remediation: None,
            baseline_status: None,
            skipped: false,
            tool: None,
        }
    }
}

pub type Result<T> = std::result::Result<T, RepoctlError>;
