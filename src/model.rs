//! Canonical shared models for all repoctl layers.
//!
//! Types here are the contract between discovery, configuration, execution,
//! policy, Kaizen, Git, agent, and reporting. Keep serialization stable.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

pub use crate::error::{ErrorClass, Severity};

// ---------------------------------------------------------------------------
// Languages and files
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Python,
    JavaScript,
    TypeScript,
    Rust,
}

impl Language {
    pub const ALL: [Language; 4] = [
        Language::Python,
        Language::JavaScript,
        Language::TypeScript,
        Language::Rust,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Rust => "rust",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Python => &["py", "pyi"],
            Self::JavaScript => &["js", "mjs", "cjs", "jsx"],
            Self::TypeScript => &["ts", "mts", "cts", "tsx"],
            Self::Rust => &["rs"],
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext {
            "py" | "pyi" => Some(Self::Python),
            "js" | "mjs" | "cjs" | "jsx" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" | "tsx" => Some(Self::TypeScript),
            "rs" => Some(Self::Rust),
            _ => None,
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Language {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "python" | "py" => Ok(Self::Python),
            "javascript" | "js" => Ok(Self::JavaScript),
            "typescript" | "ts" => Ok(Self::TypeScript),
            "rust" | "rs" => Ok(Self::Rust),
            other => Err(format!("unsupported language '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileClass {
    ApplicationSource,
    Test,
    ExampleOrFixture,
    Configuration,
    Generated,
    Vendored,
    BuildOutput,
    Unknown,
}

impl FileClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ApplicationSource => "application_source",
            Self::Test => "test",
            Self::ExampleOrFixture => "example_or_fixture",
            Self::Configuration => "configuration",
            Self::Generated => "generated",
            Self::Vendored => "vendored",
            Self::BuildOutput => "build_output",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for FileClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Extension,
    Manifest,
    Lockfile,
    Workspace,
    Toolchain,
    ConventionalPath,
    Ignore,
    Config,
}

impl EvidenceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Extension => "extension",
            Self::Manifest => "manifest",
            Self::Lockfile => "lockfile",
            Self::Workspace => "workspace",
            Self::Toolchain => "toolchain",
            Self::ConventionalPath => "conventional_path",
            Self::Ignore => "ignore",
            Self::Config => "config",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectionEvidence {
    pub kind: EvidenceKind,
    pub path: String,
    pub detail: Option<String>,
}

impl DetectionEvidence {
    pub fn new(kind: EvidenceKind, path: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            kind,
            path: path.into(),
            detail,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LanguageDetection {
    pub language: Language,
    /// Confidence in [0.0, 1.0].
    pub confidence: f32,
    pub evidence: Vec<DetectionEvidence>,
    pub file_count: usize,
    pub manifest_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub root: String,
    pub name: String,
    pub language: Language,
    pub manifest: String,
    pub lockfile: Option<String>,
    pub package_manager: Option<String>,
    pub toolchain: Option<String>,
    pub source_roots: Vec<String>,
    pub test_roots: Vec<String>,
    pub dependencies: Vec<String>,
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub root: String,
    /// e.g. "cargo", "npm", "pnpm", "yarn", "python".
    pub kind: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Classification {
    pub path: String,
    pub class: FileClass,
    pub language: Option<Language>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCounts {
    pub total: usize,
    pub source: usize,
    pub tests: usize,
    pub configuration: usize,
    pub generated: usize,
    pub vendored: usize,
    pub build_output: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub languages: Vec<LanguageDetection>,
    pub packages: Vec<Package>,
    pub workspaces: Vec<Workspace>,
    pub files: Vec<Classification>,
    pub counts: FileCounts,
    pub excluded: Vec<String>,
}

impl Project {
    pub fn detected_languages(&self) -> Vec<Language> {
        self.languages.iter().map(|l| l.language).collect()
    }
}

// ---------------------------------------------------------------------------
// Detection and toolchain status
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStatus {
    pub name: String,
    pub command: String,
    pub version: Option<String>,
    pub available: bool,
    pub required: bool,
    pub purpose: String,
    pub install_hint: Option<String>,
}

// ---------------------------------------------------------------------------
// Execution model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskKind {
    FormatCheck,
    Lint,
    Typecheck,
    UnitTests,
    IntegrationTests,
    Build,
    SecurityAudit,
    DependencyAudit,
    SecretScan,
    StaticAnalysis,
    ConfigValidate,
    Architecture,
    Ownership,
    Invariants,
    Documentation,
    KaizenStrict,
    KaizenRatchet,
    GitDiff,
    ChangedFilePolicies,
    AffectedTests,
    Custom(String),
}

impl TaskKind {
    pub fn as_str(&self) -> String {
        match self {
            Self::Custom(s) => s.clone(),
            other => serde_json::to_value(other)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    Required,
    Optional,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub version_args: Option<Vec<String>>,
    pub requirement: Requirement,
    pub language: Option<Language>,
    pub purpose: String,
    pub install_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub kind: TaskKind,
    pub label: String,
    pub language: Option<Language>,
    pub requirement: Requirement,
    pub command: Option<Vec<String>>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
    pub timeout_secs: u64,
    pub depends_on: Vec<String>,
    pub tool: Option<Tool>,
    pub skipped_reason: Option<String>,
}

impl Task {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        kind: TaskKind,
        label: impl Into<String>,
        command: Vec<String>,
        cwd: Option<String>,
        requirement: Requirement,
        language: Option<Language>,
        tool: Option<Tool>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            language,
            requirement,
            command: Some(command),
            cwd,
            env: BTreeMap::new(),
            timeout_secs: 300,
            depends_on: Vec::new(),
            tool,
            skipped_reason: None,
        }
    }

    pub fn skipped(
        id: impl Into<String>,
        kind: TaskKind,
        label: impl Into<String>,
        language: Option<Language>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            language,
            requirement: Requirement::Optional,
            command: None,
            cwd: None,
            env: BTreeMap::new(),
            timeout_secs: 0,
            depends_on: Vec::new(),
            tool: None,
            skipped_reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Passed,
    Failed,
    Skipped,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResult {
    pub task_id: String,
    pub label: String,
    pub kind: TaskKind,
    pub status: TaskStatus,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub tool_version: Option<String>,
    pub command: Option<Vec<String>>,
    pub diagnostics: Vec<crate::error::Diagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Passed,
    Failed,
    Partial,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Partial => "partial",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cancelled: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReport {
    pub command: String,
    pub project_root: String,
    pub started_at: String,
    pub duration_ms: u64,
    pub status: RunStatus,
    pub tasks: Vec<TaskResult>,
    pub diagnostics: Vec<crate::error::Diagnostic>,
    pub summary: RunSummary,
}

// ---------------------------------------------------------------------------
// Kaizen and policy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaselineStatus {
    New,
    Baseline,
    Fixed,
    AlwaysFail,
}

impl BaselineStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Baseline => "baseline",
            Self::Fixed => "fixed",
            Self::AlwaysFail => "always_fail",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineEntry {
    pub rule_id: String,
    pub fingerprint: String,
    pub path: String,
    pub severity: Severity,
    pub message: String,
    pub first_seen: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub generated_by: String,
    pub entries: Vec<BaselineEntry>,
}

impl Default for Baseline {
    fn default() -> Self {
        Self {
            version: 1,
            generated_by: "repoctl".to_string(),
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleCategory {
    Structure,
    Source,
    Architecture,
    Documentation,
    Git,
    Security,
    Invariants,
}

impl RuleCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Structure => "structure",
            Self::Source => "source",
            Self::Architecture => "architecture",
            Self::Documentation => "documentation",
            Self::Git => "git",
            Self::Security => "security",
            Self::Invariants => "invariants",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Internal policy/baseline correlation key; never emitted in reports.
    #[serde(skip_serializing, default)]
    pub rule_id: String,
    pub category: RuleCategory,
    pub severity: Severity,
    pub path: String,
    pub line: Option<u32>,
    pub message: String,
    pub rationale: String,
    pub remediation: String,
    pub fingerprint: String,
    pub baseline_status: BaselineStatus,
    pub language: Option<Language>,
    pub file_class: Option<FileClass>,
    pub baseline_eligible: bool,
    pub exception: Option<String>,
}

impl Finding {
    pub fn new(
        rule_id: impl Into<String>,
        category: RuleCategory,
        severity: Severity,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let rule_id = rule_id.into();
        let path = path.into();
        let message = message.into();
        let fingerprint = make_stable_fingerprint(&rule_id, &path, None, &message);
        Self {
            rule_id,
            category,
            severity,
            path,
            line: None,
            message,
            rationale: String::new(),
            remediation: String::new(),
            fingerprint,
            baseline_status: BaselineStatus::New,
            language: None,
            file_class: None,
            baseline_eligible: true,
            exception: None,
        }
    }

    pub fn with_line(mut self, line: u32) -> Self {
        self.line = Some(line);
        self.fingerprint =
            make_stable_fingerprint(&self.rule_id, &self.path, self.line, &self.message);
        self
    }

    /// Legacy message-based fingerprint, retained so grandfathered baseline
    /// entries written by earlier versions keep matching without editing them.
    pub fn legacy_fingerprint(&self) -> String {
        make_fingerprint(&self.rule_id, &self.path, &self.message)
    }

    /// Canonical and legacy baseline keys for this finding, in match order.
    pub fn fingerprint_keys(&self) -> (String, String) {
        (self.fingerprint.clone(), self.legacy_fingerprint())
    }

    pub fn with_rationale(mut self, rationale: impl Into<String>) -> Self {
        self.rationale = rationale.into();
        self
    }

    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = remediation.into();
        self
    }

    pub fn with_language(mut self, language: Language) -> Self {
        self.language = Some(language);
        self
    }

    pub fn with_file_class(mut self, class: FileClass) -> Self {
        self.file_class = Some(class);
        self
    }

    pub fn ineligible_for_baseline(mut self) -> Self {
        self.baseline_eligible = false;
        self
    }
}

/// Stable hash over rule, normalized path, and normalized message.
///
/// Retained for backward compatibility with legacy baselines and v0 migration.
pub fn make_fingerprint(rule_id: &str, path: &str, message: &str) -> String {
    let normalized_path = path.replace('\\', "/").trim_start_matches("./").to_string();
    let normalized_message = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut hasher = Sha256::new();
    hasher.update(rule_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_path.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_message.as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

/// Collapse numeric metrics (line spans, complexity counters, thresholds) so
/// prose or metric updates do not invalidate a grandfathered violation.
pub fn normalize_metrics(message: &str) -> String {
    let mut out = String::new();
    let mut digits = false;
    for ch in message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        if ch.is_ascii_digit() {
            if !digits {
                out.push('#');
                digits = true;
            }
        } else {
            out.push(ch);
            digits = false;
        }
    }
    out
}

/// Canonical fingerprint over rule, normalized path, line, and a numeric-
/// normalized message. Metric changes (line spans, complexity counters) do not
/// invalidate grandfathered violations, while distinct rules, locations, and
/// finding kinds stay separate.
pub fn make_stable_fingerprint(
    rule_id: &str,
    path: &str,
    line: Option<u32>,
    message: &str,
) -> String {
    let normalized_path = path.replace('\\', "/").trim_start_matches("./").to_string();
    let normalized_message = normalize_metrics(message);
    let mut hasher = Sha256::new();
    hasher.update(rule_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_path.as_bytes());
    hasher.update(b"\0");
    hasher.update(line.unwrap_or(0).to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_message.as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

/// Whether a baseline entry grandfathered this finding.
///
/// Matches canonical stable fingerprints, exact legacy message hashes, and
/// legacy entries whose message differs only in numeric metrics.
pub fn finding_matches_baseline_entry(finding: &Finding, entry: &BaselineEntry) -> bool {
    let (stable, legacy) = finding.fingerprint_keys();
    if entry.fingerprint == stable || entry.fingerprint == legacy {
        return true;
    }
    let same_rule_and_path = entry.rule_id == finding.rule_id
        && entry.path.replace('\\', "/").trim_start_matches("./")
            == finding.path.replace('\\', "/").trim_start_matches("./");
    same_rule_and_path
        && entry.fingerprint == make_fingerprint(&entry.rule_id, &entry.path, &entry.message)
        && normalize_metrics(&entry.message) == normalize_metrics(&finding.message)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KaizenReport {
    pub findings: Vec<Finding>,
    pub baseline_count: usize,
    pub new_violations: usize,
    pub fixed_violations: usize,
    /// Baseline entries with no corresponding current finding (full runs only).
    #[serde(default)]
    pub stale_baseline_entries: usize,
    /// Scoped exceptions whose `expires` date has passed.
    #[serde(default)]
    pub expired_exceptions: usize,
    pub passed: bool,
    /// Internal rule count/correlation detail; never emitted in reports.
    #[serde(skip_serializing, default)]
    pub rules_evaluated: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedException {
    pub rule_id: String,
    pub path: String,
    pub reason: String,
    pub owner: String,
    pub expires: Option<String>,
}

// ---------------------------------------------------------------------------
// Git model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitChange {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub added: usize,
    pub deleted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffReport {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub clean_tree: bool,
    pub staged: Vec<GitChange>,
    pub unstaged: Vec<GitChange>,
    pub untracked: Vec<String>,
    pub commit_message: Option<String>,
    pub message_valid: Option<bool>,
    pub message_errors: Vec<String>,
}

impl Default for GitDiffReport {
    fn default() -> Self {
        Self {
            branch: None,
            head: None,
            clean_tree: true,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            commit_message: None,
            message_valid: None,
            message_errors: Vec::new(),
        }
    }
}

impl GitDiffReport {
    pub fn all_changed_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .staged
            .iter()
            .chain(self.unstaged.iter())
            .map(|c| c.path.clone())
            .collect();
        paths.extend(self.untracked.iter().cloned());
        paths.sort();
        paths.dedup();
        paths
    }
}

// ---------------------------------------------------------------------------
// Agent model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentContext {
    pub project_name: String,
    pub root: String,
    pub languages: Vec<String>,
    pub packages: Vec<String>,
    pub config_paths: Vec<String>,
    pub ownership_summary: BTreeMap<String, String>,
    pub invariants: Vec<String>,
    pub commands: Vec<String>,
    pub missing_tools: Vec<String>,
    pub git_status: String,
    pub changed_paths: Vec<String>,
    pub recommended_checks: Vec<String>,
    pub agent_rules: Vec<String>,
}

// ---------------------------------------------------------------------------
// Reports and diagnostics helper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Human,
    Json,
    Sarif,
}

impl std::str::FromStr for OutputFormat {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "human" | "text" => Ok(Self::Human),
            "json" => Ok(Self::Json),
            "sarif" => Ok(Self::Sarif),
            other => Err(format!("unsupported output format '{other}'")),
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Human => f.write_str("human"),
            Self::Json => f.write_str("json"),
            Self::Sarif => f.write_str("sarif"),
        }
    }
}

/// Convert findings into normalized diagnostics with full Kaizen metadata.
/// Only blocking findings (new or always-fail, not excepted, not baselined)
/// are emitted as non-skipped diagnostics; everything else is reported as
/// skipped so gates stay honest without failing on grandfathered debt.
pub fn findings_to_diagnostics(
    findings: &[Finding],
    _failing: bool,
) -> Vec<crate::error::Diagnostic> {
    findings
        .iter()
        .map(|f| {
            let blocking = f.exception.is_none()
                && !matches!(
                    f.baseline_status,
                    BaselineStatus::Baseline | BaselineStatus::Fixed
                );
            let mut d = crate::error::Diagnostic {
                class: ErrorClass::PolicyViolation,
                severity: f.severity,
                message: f.message.clone(),
                path: Some(f.path.clone()),
                line: f.line,
                rationale: if f.rationale.is_empty() {
                    None
                } else {
                    Some(f.rationale.clone())
                },
                remediation: if f.remediation.is_empty() {
                    None
                } else {
                    Some(f.remediation.clone())
                },
                baseline_status: Some(f.baseline_status),
                skipped: !blocking,
                tool: None,
            };
            if !blocking {
                if let Some(exc) = &f.exception {
                    d.message = format!("{} [excepted: {exc}]", f.message);
                }
            }
            d
        })
        .collect()
}

/// Resolve and normalize a relative path against the project root.
pub fn normalize_relative(root: &Path, path: &Path) -> String {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let normalized = normalize_path(&joined);
    normalized
        .strip_prefix(normalize_path(root))
        .unwrap_or(&normalized)
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

/// Lexically normalize `.` and `..` components without touching the filesystem.
///
/// On Windows, `std::fs::canonicalize` returns a `\\?\` verbatim prefix that
/// `std::env::current_dir()` does not include; strip it so equivalent paths
/// compare and strip prefixes consistently.
pub fn normalize_path(path: &Path) -> PathBuf {
    use std::path::{Component, Prefix};
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::VerbatimDisk(drive) => out.push(format!("{}:\\", drive as char)),
                Prefix::VerbatimUNC(server, share) => out.push(format!(
                    "\\\\{}\\{}",
                    server.to_string_lossy(),
                    share.to_string_lossy()
                )),
                _ => out.push(prefix.as_os_str()),
            },
            other => out.push(other),
        }
    }
    out
}

/// Convert a JSON-serializable value to a deterministic pretty JSON string.
pub fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, crate::error::RepoctlError> {
    serde_json::to_string_pretty(value)
        .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::normalize_path;
    use std::path::Path;

    #[test]
    fn normalize_path_collapses_dot_and_parent() {
        assert_eq!(
            normalize_path(Path::new("/a/b/../c/./d")),
            Path::new("/a/c/d")
        );
    }

    #[cfg(windows)]
    #[test]
    fn normalize_path_strips_windows_verbatim_prefix() {
        assert_eq!(
            normalize_path(Path::new(r"\\?\C:\Users\demo\repo")),
            Path::new(r"C:\Users\demo\repo")
        );
        assert_eq!(
            normalize_path(Path::new(r"\\?\UNC\server\share\repo")),
            Path::new(r"\\server\share\repo")
        );
    }
}
