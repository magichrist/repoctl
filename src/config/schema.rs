//! Versioned `.repoctl` configuration schema (v1).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::model::{Language, Requirement, ScopedException};

pub const CONFIG_VERSION: u32 = 1;
pub const POLICIES_VERSION: u32 = 1;
pub const WORKFLOW_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LanguagesSetting {
    Auto(String),
    Explicit(Vec<Language>),
}

impl Default for LanguagesSetting {
    fn default() -> Self {
        Self::Auto("auto".to_string())
    }
}

impl LanguagesSetting {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto(s) if s.eq_ignore_ascii_case("auto"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AutoOrPaths {
    Auto(String),
    Paths(Vec<String>),
}

impl Default for AutoOrPaths {
    fn default() -> Self {
        Self::Auto("auto".to_string())
    }
}

impl AutoOrPaths {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto(s) if s.eq_ignore_ascii_case("auto"))
    }

    pub fn paths(&self) -> Vec<String> {
        match self {
            Self::Auto(_) => Vec::new(),
            Self::Paths(p) => p.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolSelection(pub BTreeMap<String, String>);

impl ToolSelection {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub languages: LanguagesSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectionConfig {
    pub enabled: bool,
    pub supported: Vec<Language>,
    pub monorepo: bool,
    pub classify_generated: bool,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            supported: Language::ALL.to_vec(),
            monorepo: true,
            classify_generated: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathsConfig {
    pub source: AutoOrPaths,
    pub tests: AutoOrPaths,
    pub exclude: Vec<String>,
}

impl Default for PathsConfig {
    fn default() -> Self {
        Self {
            source: AutoOrPaths::default(),
            tests: AutoOrPaths::default(),
            exclude: default_excludes(),
        }
    }
}

pub fn default_excludes() -> Vec<String> {
    [
        ".git",
        ".venv",
        "venv",
        "node_modules",
        "target",
        "dist",
        "build",
        ".mypy_cache",
        ".pytest_cache",
        "__pycache__",
        ".ruff_cache",
        ".next",
        ".cache",
        "coverage",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsConfig {
    #[serde(skip_serializing_if = "ToolSelection::is_empty")]
    pub python: ToolSelection,
    #[serde(skip_serializing_if = "ToolSelection::is_empty")]
    pub javascript: ToolSelection,
    #[serde(skip_serializing_if = "ToolSelection::is_empty")]
    pub typescript: ToolSelection,
    #[serde(skip_serializing_if = "ToolSelection::is_empty")]
    pub rust: ToolSelection,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            python: tool_map(&[
                ("formatter", "ruff"),
                ("linter", "ruff"),
                ("typechecker", "pyright"),
                ("tester", "pytest"),
            ]),
            javascript: tool_map(&[
                ("formatter", "prettier"),
                ("linter", "eslint"),
                ("tester", "auto"),
            ]),
            typescript: tool_map(&[
                ("formatter", "prettier"),
                ("linter", "eslint"),
                ("typechecker", "tsc"),
                ("tester", "auto"),
            ]),
            rust: tool_map(&[
                ("formatter", "rustfmt"),
                ("linter", "clippy"),
                ("typechecker", "cargo-check"),
                ("tester", "cargo"),
            ]),
        }
    }
}

fn tool_map(entries: &[(&str, &str)]) -> ToolSelection {
    ToolSelection(
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
    )
}

impl ToolsConfig {
    pub fn for_language(&self, language: Language) -> &ToolSelection {
        match language {
            Language::Python => &self.python,
            Language::JavaScript => &self.javascript,
            Language::TypeScript => &self.typescript,
            Language::Rust => &self.rust,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsConfig {
    pub enabled: bool,
    pub instruction_file: String,
    pub require_plan: bool,
    pub require_final_verification: bool,
}

impl Default for AgentsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            instruction_file: "AGENTS.md".to_string(),
            require_plan: true,
            require_final_verification: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowSettings {
    pub incremental_tests: bool,
    pub full_verification_on_release: bool,
    pub max_parallel_tasks: usize,
}

impl Default for WorkflowSettings {
    fn default() -> Self {
        Self {
            incremental_tests: true,
            full_verification_on_release: true,
            max_parallel_tasks: 4,
        }
    }
}

/// A declarative, user-defined task merged with adapter-generated tasks.
///
/// Commands are always argument arrays (never shell strings); `cwd` is resolved
/// inside the project root by the execution runner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTaskSpec {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub requirement: Requirement,
    pub language: Option<Language>,
    pub depends_on: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub timeout_secs: Option<u64>,
    pub enabled: bool,
}

impl Default for CustomTaskSpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            kind: String::new(),
            command: Vec::new(),
            cwd: None,
            requirement: Requirement::Required,
            language: None,
            depends_on: Vec::new(),
            env: BTreeMap::new(),
            timeout_secs: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub project: ProjectConfig,
    pub detection: DetectionConfig,
    pub paths: PathsConfig,
    pub tools: ToolsConfig,
    pub agents: AgentsConfig,
    pub workflow: WorkflowSettings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<CustomTaskSpec>,
    pub exceptions: Vec<ScopedException>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            project: ProjectConfig::default(),
            detection: DetectionConfig::default(),
            paths: PathsConfig::default(),
            tools: ToolsConfig::default(),
            agents: AgentsConfig::default(),
            workflow: WorkflowSettings::default(),
            tasks: Vec::new(),
            exceptions: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// policies.yaml
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchitecturePolicy {
    pub ownership_file: String,
    pub reject_circular_dependencies: bool,
    pub enforce_boundaries: bool,
    pub forbidden_imports: Vec<(String, String)>,
}

impl Default for ArchitecturePolicy {
    fn default() -> Self {
        Self {
            ownership_file: "docs/ownership.yaml".to_string(),
            reject_circular_dependencies: true,
            enforce_boundaries: true,
            forbidden_imports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InvariantsPolicy {
    pub file: String,
    pub enforce: bool,
}

impl Default for InvariantsPolicy {
    fn default() -> Self {
        Self {
            file: "docs/invariants.md".to_string(),
            enforce: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComplexityPolicy {
    pub max_cyclomatic: usize,
    pub max_function_lines: usize,
    pub max_file_lines: usize,
    pub exclusions: Vec<String>,
}

impl Default for ComplexityPolicy {
    fn default() -> Self {
        Self {
            max_cyclomatic: 20,
            max_function_lines: 80,
            max_file_lines: 1500,
            exclusions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitPolicy {
    pub conventional_commits: bool,
    pub max_subject_length: usize,
    pub max_subject_words: usize,
    pub inspect_staged_and_unstaged: bool,
    pub reject_secrets: bool,
    pub prohibited_files: Vec<String>,
}

impl Default for GitPolicy {
    fn default() -> Self {
        Self {
            conventional_commits: true,
            max_subject_length: 72,
            max_subject_words: 10,
            inspect_staged_and_unstaged: true,
            reject_secrets: true,
            prohibited_files: default_prohibited_files(),
        }
    }
}

pub fn default_prohibited_files() -> Vec<String> {
    [
        ".env",
        ".env.local",
        ".env.production",
        "id_rsa",
        "id_ed25519",
        "*.pem",
        "*.key",
        "*.p12",
        "*.pfx",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocumentationPolicy {
    pub check_public_api: bool,
    pub detect_config_drift: bool,
}

impl Default for DocumentationPolicy {
    fn default() -> Self {
        Self {
            check_public_api: true,
            detect_config_drift: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityPolicy {
    pub secret_scan: bool,
    pub dependency_audit: bool,
    pub static_analysis: bool,
}

impl Default for SecurityPolicy {
    fn default() -> Self {
        Self {
            secret_scan: true,
            dependency_audit: true,
            static_analysis: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KaizenPolicy {
    pub enabled: bool,
    pub ratchet: bool,
    pub reject_new_violations: bool,
    pub strict_on_commit: bool,
}

impl Default for KaizenPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            ratchet: true,
            reject_new_violations: true,
            strict_on_commit: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policies {
    pub version: u32,
    pub architecture: ArchitecturePolicy,
    pub invariants: InvariantsPolicy,
    pub complexity: ComplexityPolicy,
    pub git: GitPolicy,
    pub documentation: DocumentationPolicy,
    pub security: SecurityPolicy,
    pub kaizen: KaizenPolicy,
    pub exceptions: Vec<ScopedException>,
}

impl Default for Policies {
    fn default() -> Self {
        Self {
            version: POLICIES_VERSION,
            architecture: ArchitecturePolicy::default(),
            invariants: InvariantsPolicy::default(),
            complexity: ComplexityPolicy::default(),
            git: GitPolicy::default(),
            documentation: DocumentationPolicy::default(),
            security: SecurityPolicy::default(),
            kaizen: KaizenPolicy::default(),
            exceptions: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// workflows/default.yaml (optional)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowFile {
    pub version: u32,
    pub workflows: BTreeMap<String, WorkflowDefinition>,
}
