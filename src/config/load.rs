//! Loading and validation of `.repoctl` configuration files.
//!
//! All functions are read-only. Missing required files fall back to built-in
//! defaults; a missing optional workflow yields `Ok(None)`.

use std::fs;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde_yaml::{Mapping, Value};

use crate::config::migrate::{check_version, map_get, migrate_yaml_map};
use crate::config::schema::{
    default_excludes, default_prohibited_files, AgentsConfig, ArchitecturePolicy, AutoOrPaths,
    ComplexityPolicy, Config, DetectionConfig, DocumentationPolicy, GitPolicy, InvariantsPolicy,
    KaizenPolicy, LanguagesSetting, PathsConfig, Policies, ProjectConfig, SecurityPolicy,
    ToolSelection, ToolsConfig, WorkflowFile, WorkflowSettings, CONFIG_VERSION, POLICIES_VERSION,
    WORKFLOW_VERSION,
};
use crate::error::{Diagnostic, RepoctlError, Result};
use crate::model::{Baseline, Language, ScopedException};

pub const CONFIG_FILE: &str = ".repoctl/config.yaml";
pub const POLICIES_FILE: &str = ".repoctl/policies.yaml";
pub const WORKFLOW_FILE: &str = ".repoctl/workflows/default.yaml";
pub const BASELINE_FILE: &str = ".repoctl/baseline.json";

const CONFIG_KEYS: &[&str] = &[
    "version",
    "project",
    "detection",
    "paths",
    "tools",
    "agents",
    "workflow",
    "exceptions",
];
const PROJECT_KEYS: &[&str] = &["name", "languages"];
const DETECTION_KEYS: &[&str] = &["enabled", "supported", "monorepo", "classify_generated"];
const PATHS_KEYS: &[&str] = &["source", "tests", "exclude"];
const TOOLS_KEYS: &[&str] = &["python", "javascript", "typescript", "rust"];
const AGENTS_KEYS: &[&str] = &[
    "enabled",
    "instruction_file",
    "require_plan",
    "require_final_verification",
];
const WORKFLOW_SETTINGS_KEYS: &[&str] = &[
    "incremental_tests",
    "full_verification_on_release",
    "max_parallel_tasks",
];

const POLICIES_KEYS: &[&str] = &[
    "version",
    "architecture",
    "invariants",
    "complexity",
    "git",
    "documentation",
    "security",
    "kaizen",
    "exceptions",
];
const ARCHITECTURE_KEYS: &[&str] = &[
    "ownership_file",
    "reject_circular_dependencies",
    "enforce_boundaries",
    "forbidden_imports",
];
const INVARIANTS_KEYS: &[&str] = &["file", "enforce"];
const COMPLEXITY_KEYS: &[&str] = &[
    "max_cyclomatic",
    "max_function_lines",
    "max_file_lines",
    "exclusions",
];
const GIT_POLICY_KEYS: &[&str] = &[
    "conventional_commits",
    "max_subject_length",
    "max_subject_words",
    "inspect_staged_and_unstaged",
    "reject_secrets",
    "prohibited_files",
];
const DOCUMENTATION_KEYS: &[&str] = &["check_public_api", "detect_config_drift"];
const SECURITY_KEYS: &[&str] = &["secret_scan", "dependency_audit", "static_analysis"];
const KAIZEN_KEYS: &[&str] = &[
    "enabled",
    "ratchet",
    "reject_new_violations",
    "strict_on_commit",
];

const EXCEPTION_KEYS: &[&str] = &["rule_id", "path", "reason", "owner", "expires"];

pub fn load_config(root: &Path) -> Result<Config> {
    let Some(value) = read_yaml(root, CONFIG_FILE)? else {
        return Ok(Config::default());
    };
    let version = yaml_version(&value, CONFIG_FILE)?;
    let (version, migrated) = migrate_yaml_map(version, &value)?;
    check_version(version, CONFIG_VERSION, CONFIG_FILE)?;
    config_from_value(&migrated, CONFIG_FILE)
}

pub fn load_policies(root: &Path) -> Result<Policies> {
    let Some(value) = read_yaml(root, POLICIES_FILE)? else {
        return Ok(Policies::default());
    };
    let version = yaml_version(&value, POLICIES_FILE)?;
    let (version, migrated) = migrate_yaml_map(version, &value)?;
    check_version(version, POLICIES_VERSION, POLICIES_FILE)?;
    policies_from_value(&migrated, POLICIES_FILE)
}

pub fn load_workflow(root: &Path) -> Result<Option<WorkflowFile>> {
    let Some(value) = read_yaml(root, WORKFLOW_FILE)? else {
        return Ok(None);
    };
    let version = yaml_version(&value, WORKFLOW_FILE)?;
    check_version(version, WORKFLOW_VERSION, WORKFLOW_FILE)?;
    from_yaml_value(&value, WORKFLOW_FILE).map(Some)
}

pub fn load_baseline(root: &Path) -> Result<Baseline> {
    let path = root.join(BASELINE_FILE);
    if !path.is_file() {
        return Ok(Baseline::default());
    }
    let text = fs::read_to_string(&path)?;
    let baseline: Baseline = serde_json::from_str(&text).map_err(|e| {
        RepoctlError::Configuration(format!("CFG002: {BASELINE_FILE}: invalid JSON: {e}"))
    })?;
    check_version(baseline.version, 1, BASELINE_FILE)?;
    Ok(baseline)
}

/// Validate every present `.repoctl` file without modifying anything.
///
/// Diagnostic IDs:
/// - `CFG001`: unsupported schema version
/// - `CFG002`: malformed YAML/JSON or wrong document shape
/// - `CFG003`: unknown field
/// - `CFG004`: invalid language name
/// - `CFG005`: invalid path/exclude pattern
/// - `CFG006`: invalid baseline entry (fingerprint, severity, path, or rule)
/// - `CFG007`: invalid workflow task name
/// - `CFG008`: invalid scoped exception
pub fn validate_config(root: &Path) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    validate_yaml_file(root, CONFIG_FILE, &mut diagnostics, validate_config_value);
    validate_yaml_file(
        root,
        POLICIES_FILE,
        &mut diagnostics,
        validate_policies_value,
    );
    validate_yaml_file(
        root,
        WORKFLOW_FILE,
        &mut diagnostics,
        validate_workflow_value,
    );
    validate_baseline_file(root, &mut diagnostics);
    diagnostics.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.message.cmp(&b.message))
    });
    diagnostics
}

/// Existing `.repoctl/...` files as sorted repository-relative POSIX paths.
pub fn config_paths(root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    collect_config_paths(root, root.join(".repoctl"), &mut paths);
    paths.sort();
    paths.dedup();
    paths
}

fn collect_config_paths(root: &Path, dir: std::path::PathBuf, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_symlink() {
            if !symlink_inside_root(root, &path) {
                continue;
            }
            if path.is_dir() {
                continue;
            }
        }
        if file_type.is_dir() {
            collect_config_paths(root, path, out);
        } else if file_type.is_file() {
            out.push(crate::model::normalize_relative(root, &path));
        }
    }
}

pub(crate) fn symlink_inside_root(root: &Path, link: &Path) -> bool {
    let Ok(root_canon) = fs::canonicalize(root) else {
        return false;
    };
    let Ok(target) = fs::canonicalize(link) else {
        return false;
    };
    target.starts_with(root_canon)
}

fn read_yaml(root: &Path, rel: &str) -> Result<Option<Value>> {
    let path = root.join(rel);
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)?;
    let value: Value = serde_yaml::from_str(&text)
        .map_err(|e| RepoctlError::Configuration(format!("CFG002: {rel}: invalid YAML: {e}")))?;
    Ok(Some(value))
}

fn from_yaml_value<T: DeserializeOwned>(value: &Value, rel: &str) -> Result<T> {
    serde_yaml::from_value(value.clone())
        .map_err(|e| RepoctlError::Configuration(format!("CFG002: {rel}: {e}")))
}

// Manual deserialization for Config/Policies so language names like
// `javascript`/`typescript` parse through Language::from_str (the schema's
// serde rename would otherwise require snake_case variants).

fn config_from_value(value: &Value, rel: &str) -> Result<Config> {
    let map = value.as_mapping().ok_or_else(|| {
        RepoctlError::Configuration(format!("CFG002: {rel}: expected a YAML mapping"))
    })?;
    let version = u32_from(map, "version", rel).unwrap_or(CONFIG_VERSION);
    Ok(Config {
        version,
        project: project_config_from(map_get(map, "project"), rel)?,
        detection: detection_config_from(map_get(map, "detection"), rel)?,
        paths: paths_config_from(map_get(map, "paths"), rel)?,
        tools: tools_config_from(map_get(map, "tools"), rel)?,
        agents: agents_config_from(map_get(map, "agents"), rel)?,
        workflow: workflow_config_from(map_get(map, "workflow"), rel)?,
        exceptions: scoped_exceptions(map_get(map, "exceptions"), rel)?,
    })
}

fn policies_from_value(value: &Value, rel: &str) -> Result<Policies> {
    let map = value.as_mapping().ok_or_else(|| {
        RepoctlError::Configuration(format!("CFG002: {rel}: expected a YAML mapping"))
    })?;
    let version = u32_from(map, "version", rel).unwrap_or(POLICIES_VERSION);
    Ok(Policies {
        version,
        architecture: architecture_from(map_get(map, "architecture"), rel)?,
        invariants: invariants_from(map_get(map, "invariants"), rel)?,
        complexity: complexity_from(map_get(map, "complexity"), rel)?,
        git: git_policy_from(map_get(map, "git"), rel)?,
        documentation: documentation_from(map_get(map, "documentation"), rel)?,
        security: security_from(map_get(map, "security"), rel)?,
        kaizen: kaizen_from(map_get(map, "kaizen"), rel)?,
        exceptions: scoped_exceptions(map_get(map, "exceptions"), rel)?,
    })
}

fn u32_from(map: &Mapping, key: &str, rel: &str) -> Result<u32> {
    match map_get(map, key) {
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| RepoctlError::Configuration(format!("CFG002: {rel}: invalid {key}"))),
        Some(_) => Err(RepoctlError::Configuration(format!(
            "CFG002: {rel}: invalid {key}"
        ))),
        None => Err(RepoctlError::Configuration(format!(
            "CFG002: {rel}: missing {key}"
        ))),
    }
}

fn str_from(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

/// Normalize serde snake_case enum forms (`java_script`, `type_script`) to the
/// user-friendly names accepted by `Language::from_str`.
fn normalize_language_name(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    match lower.as_str() {
        "java_script" => "javascript".to_string(),
        "type_script" => "typescript".to_string(),
        _ => lower,
    }
}

fn bool_from(value: Option<&Value>) -> Option<bool> {
    value.and_then(Value::as_bool)
}

fn usize_from(value: Option<&Value>, rel: &str) -> Result<Option<usize>> {
    match value {
        None => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .map(Some)
            .ok_or_else(|| RepoctlError::Configuration(format!("CFG002: {rel}: invalid usize"))),
        Some(_) => Err(RepoctlError::Configuration(format!(
            "CFG002: {rel}: invalid usize"
        ))),
    }
}

fn str_list_from(value: Option<&Value>) -> Option<Vec<String>> {
    value.and_then(|v| v.as_sequence()).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

fn project_config_from(value: Option<&Value>, rel: &str) -> Result<ProjectConfig> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(ProjectConfig {
        name: str_from(map_get(map, "name")),
        languages: languages_setting(map_get(map, "languages"), rel)?,
    })
}

fn detection_config_from(value: Option<&Value>, rel: &str) -> Result<DetectionConfig> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(DetectionConfig {
        enabled: bool_from(map_get(map, "enabled")).unwrap_or(true),
        supported: language_list(map_get(map, "supported"), rel)?,
        monorepo: bool_from(map_get(map, "monorepo")).unwrap_or(true),
        classify_generated: bool_from(map_get(map, "classify_generated")).unwrap_or(true),
    })
}

fn paths_config_from(value: Option<&Value>, _rel: &str) -> Result<PathsConfig> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    let mut exclude = str_list_from(map_get(map, "exclude")).unwrap_or_else(default_excludes);
    exclude.dedup();
    Ok(PathsConfig {
        source: auto_or_paths(map_get(map, "source")),
        tests: auto_or_paths(map_get(map, "tests")),
        exclude,
    })
}

fn tools_config_from(value: Option<&Value>, rel: &str) -> Result<ToolsConfig> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(ToolsConfig {
        python: tool_selection(map_get(map, "python"), rel)?,
        javascript: tool_selection(map_get(map, "javascript"), rel)?,
        typescript: tool_selection(map_get(map, "typescript"), rel)?,
        rust: tool_selection(map_get(map, "rust"), rel)?,
    })
}

fn agents_config_from(value: Option<&Value>, _rel: &str) -> Result<AgentsConfig> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(AgentsConfig {
        enabled: bool_from(map_get(map, "enabled")).unwrap_or(true),
        instruction_file: str_from(map_get(map, "instruction_file"))
            .unwrap_or_else(|| "AGENTS.md".to_string()),
        require_plan: bool_from(map_get(map, "require_plan")).unwrap_or(true),
        require_final_verification: bool_from(map_get(map, "require_final_verification"))
            .unwrap_or(true),
    })
}

fn workflow_config_from(value: Option<&Value>, rel: &str) -> Result<WorkflowSettings> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(WorkflowSettings {
        incremental_tests: bool_from(map_get(map, "incremental_tests")).unwrap_or(true),
        full_verification_on_release: bool_from(map_get(map, "full_verification_on_release"))
            .unwrap_or(true),
        max_parallel_tasks: usize_from(map_get(map, "max_parallel_tasks"), rel)?.unwrap_or(4),
    })
}

fn languages_setting(value: Option<&Value>, rel: &str) -> Result<LanguagesSetting> {
    match value {
        None => Ok(LanguagesSetting::default()),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("auto") => {
            Ok(LanguagesSetting::Auto("auto".to_string()))
        }
        Some(Value::String(s)) => {
            let lang = normalize_language_name(s)
                .parse::<Language>()
                .map_err(|e| RepoctlError::Configuration(format!("CFG004: {rel}: {e}")))?;
            Ok(LanguagesSetting::Explicit(vec![lang]))
        }
        Some(Value::Sequence(items)) => {
            let mut list = Vec::new();
            for item in items {
                if let Some(text) = item.as_str() {
                    let lang = normalize_language_name(text)
                        .parse::<Language>()
                        .map_err(|e| RepoctlError::Configuration(format!("CFG004: {rel}: {e}")))?;
                    list.push(lang);
                }
            }
            Ok(LanguagesSetting::Explicit(list))
        }
        Some(_) => Err(RepoctlError::Configuration(format!(
            "CFG004: {rel}: project.languages must be 'auto' or a list of language names"
        ))),
    }
}

fn language_list(value: Option<&Value>, rel: &str) -> Result<Vec<Language>> {
    match value {
        None => Ok(Language::ALL.to_vec()),
        Some(Value::String(s)) => {
            let lang = normalize_language_name(s)
                .parse::<Language>()
                .map_err(|e| RepoctlError::Configuration(format!("CFG004: {rel}: {e}")))?;
            Ok(vec![lang])
        }
        Some(Value::Sequence(items)) => {
            let mut list = Vec::new();
            for item in items {
                if let Some(text) = item.as_str() {
                    let lang = normalize_language_name(text)
                        .parse::<Language>()
                        .map_err(|e| RepoctlError::Configuration(format!("CFG004: {rel}: {e}")))?;
                    list.push(lang);
                }
            }
            Ok(list)
        }
        Some(_) => Err(RepoctlError::Configuration(format!(
            "CFG004: {rel}: detection.supported must be a list of language names"
        ))),
    }
}

fn tool_selection(value: Option<&Value>, _rel: &str) -> Result<ToolSelection> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    let mut entries = BTreeMap::new();
    for (key, val) in map {
        if let Some(key_str) = key.as_str() {
            if let Some(text) = val.as_str() {
                entries.insert(key_str.to_string(), text.to_string());
            }
        }
    }
    Ok(ToolSelection(entries))
}

fn auto_or_paths(value: Option<&Value>) -> AutoOrPaths {
    match value {
        Some(Value::String(s)) if s.eq_ignore_ascii_case("auto") => AutoOrPaths::default(),
        Some(Value::Sequence(items)) => AutoOrPaths::Paths(
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .collect(),
        ),
        _ => AutoOrPaths::default(),
    }
}

fn scoped_exceptions(value: Option<&Value>, _rel: &str) -> Result<Vec<ScopedException>> {
    let items = match value {
        None => return Ok(Vec::new()),
        Some(Value::Sequence(items)) => items,
        Some(_) => return Ok(Vec::new()),
    };
    let mut out = Vec::new();
    for item in items {
        let map = match item.as_mapping() {
            Some(m) => m,
            None => continue,
        };
        out.push(ScopedException {
            rule_id: str_from(map_get(map, "rule_id")).unwrap_or_default(),
            path: str_from(map_get(map, "path")).unwrap_or_default(),
            reason: str_from(map_get(map, "reason")).unwrap_or_default(),
            owner: str_from(map_get(map, "owner")).unwrap_or_default(),
            expires: str_from(map_get(map, "expires")),
        });
    }
    Ok(out)
}

fn architecture_from(value: Option<&Value>, _rel: &str) -> Result<ArchitecturePolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(ArchitecturePolicy {
        ownership_file: str_from(map_get(map, "ownership_file"))
            .unwrap_or_else(|| "docs/ownership.yaml".to_string()),
        reject_circular_dependencies: bool_from(map_get(map, "reject_circular_dependencies"))
            .unwrap_or(true),
        enforce_boundaries: bool_from(map_get(map, "enforce_boundaries")).unwrap_or(true),
        forbidden_imports: forbidden_imports(map_get(map, "forbidden_imports")),
    })
}

fn invariants_from(value: Option<&Value>, _rel: &str) -> Result<InvariantsPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(InvariantsPolicy {
        file: str_from(map_get(map, "file")).unwrap_or_else(|| "docs/invariants.md".to_string()),
        enforce: bool_from(map_get(map, "enforce")).unwrap_or(true),
    })
}

fn complexity_from(value: Option<&Value>, rel: &str) -> Result<ComplexityPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(ComplexityPolicy {
        max_cyclomatic: usize_from(map_get(map, "max_cyclomatic"), rel)?.unwrap_or(10),
        max_function_lines: usize_from(map_get(map, "max_function_lines"), rel)?.unwrap_or(80),
        max_file_lines: usize_from(map_get(map, "max_file_lines"), rel)?.unwrap_or(800),
        exclusions: str_list_from(map_get(map, "exclusions")).unwrap_or_default(),
    })
}

fn git_policy_from(value: Option<&Value>, rel: &str) -> Result<GitPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(GitPolicy {
        conventional_commits: bool_from(map_get(map, "conventional_commits")).unwrap_or(true),
        max_subject_length: usize_from(map_get(map, "max_subject_length"), rel)?.unwrap_or(72),
        max_subject_words: usize_from(map_get(map, "max_subject_words"), rel)?.unwrap_or(10),
        inspect_staged_and_unstaged: bool_from(map_get(map, "inspect_staged_and_unstaged"))
            .unwrap_or(true),
        reject_secrets: bool_from(map_get(map, "reject_secrets")).unwrap_or(true),
        prohibited_files: str_list_from(map_get(map, "prohibited_files"))
            .unwrap_or_else(default_prohibited_files),
    })
}

fn documentation_from(value: Option<&Value>, _rel: &str) -> Result<DocumentationPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(DocumentationPolicy {
        check_public_api: bool_from(map_get(map, "check_public_api")).unwrap_or(true),
        detect_config_drift: bool_from(map_get(map, "detect_config_drift")).unwrap_or(true),
    })
}

fn security_from(value: Option<&Value>, _rel: &str) -> Result<SecurityPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(SecurityPolicy {
        secret_scan: bool_from(map_get(map, "secret_scan")).unwrap_or(true),
        dependency_audit: bool_from(map_get(map, "dependency_audit")).unwrap_or(true),
        static_analysis: bool_from(map_get(map, "static_analysis")).unwrap_or(true),
    })
}

fn kaizen_from(value: Option<&Value>, _rel: &str) -> Result<KaizenPolicy> {
    let empty = Mapping::new();
    let map = value.and_then(Value::as_mapping).unwrap_or(&empty);
    Ok(KaizenPolicy {
        enabled: bool_from(map_get(map, "enabled")).unwrap_or(true),
        ratchet: bool_from(map_get(map, "ratchet")).unwrap_or(true),
        reject_new_violations: bool_from(map_get(map, "reject_new_violations")).unwrap_or(true),
        strict_on_commit: bool_from(map_get(map, "strict_on_commit")).unwrap_or(true),
    })
}

fn forbidden_imports(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(items) = value.and_then(Value::as_sequence) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(pair) = item.as_sequence() else {
            continue;
        };
        let mut keys = pair.iter().filter_map(|v| v.as_str().map(str::to_string));
        if let (Some(a), Some(b)) = (keys.next(), keys.next()) {
            out.push((a, b));
        }
    }
    out
}

use std::collections::BTreeMap;

pub(crate) fn yaml_version(value: &Value, rel: &str) -> Result<u32> {
    if !value.is_mapping() {
        return Err(RepoctlError::Configuration(format!(
            "CFG002: {rel}: expected a YAML mapping at the document root"
        )));
    }
    match map_get(value.as_mapping().expect("checked mapping"), "version") {
        None => Ok(0),
        Some(Value::Number(n)) => n.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| {
            RepoctlError::Configuration(format!(
                "CFG001: {rel}: invalid or unsupported schema version {n}; expected {CONFIG_VERSION}"
            ))
        }),
        Some(other) => Err(RepoctlError::Configuration(format!(
            "CFG001: {rel}: invalid schema version {other:?}; expected {CONFIG_VERSION}"
        ))),
    }
}

fn cfg_diag(id: &str, message: impl Into<String>, rel: &str) -> Diagnostic {
    Diagnostic::config(id, message).with_path(rel.to_string())
}

fn validate_yaml_file(
    root: &Path,
    rel: &str,
    out: &mut Vec<Diagnostic>,
    check: fn(&Mapping, &str, &mut Vec<Diagnostic>),
) {
    if !root.join(rel).is_file() {
        return;
    }
    match read_yaml(root, rel) {
        Ok(Some(value)) => match value.as_mapping() {
            Some(map) => check(map, rel, out),
            None => out.push(cfg_diag("CFG002", "expected a YAML mapping", rel)),
        },
        Ok(None) => {}
        Err(e) => out.push(cfg_diag("CFG002", e.to_string(), rel)),
    }
}

fn validate_version(map: &Mapping, expected: u32, rel: &str, out: &mut Vec<Diagnostic>) {
    match map_get(map, "version") {
        None => out.push(cfg_diag(
            "CFG001",
            format!("missing schema version; expected {expected}"),
            rel,
        )),
        Some(Value::Number(n)) => match n.as_u64().and_then(|v| u32::try_from(v).ok()) {
            Some(version) => {
                if let Err(e) = check_version(version, expected, rel) {
                    out.push(cfg_diag("CFG001", e.to_string(), rel));
                }
            }
            None => out.push(cfg_diag(
                "CFG001",
                format!("invalid schema version {n}; expected {expected}"),
                rel,
            )),
        },
        Some(other) => out.push(cfg_diag(
            "CFG001",
            format!("invalid schema version {other:?}; expected {expected}"),
            rel,
        )),
    }
}

fn check_unknown_fields(map: &Mapping, allowed: &[&str], rel: &str, out: &mut Vec<Diagnostic>) {
    for key in map.keys() {
        if let Some(name) = key.as_str() {
            if !allowed.contains(&name) {
                out.push(cfg_diag("CFG003", format!("unknown field '{name}'"), rel));
            }
        }
    }
}

fn check_section(
    map: &Mapping,
    section: &str,
    allowed: &[&str],
    rel: &str,
    out: &mut Vec<Diagnostic>,
) {
    if let Some(Value::Mapping(nested)) = map_get(map, section) {
        check_unknown_fields(nested, allowed, rel, out);
    } else if map_get(map, section).is_some() {
        out.push(cfg_diag(
            "CFG002",
            format!("field '{section}' must be a mapping"),
            rel,
        ));
    }
}

fn check_string_list(
    map: &Mapping,
    section: &str,
    field: &str,
    rel: &str,
    id: &str,
    check_item: impl Fn(&str) -> Option<String>,
    out: &mut Vec<Diagnostic>,
) {
    let Some(Value::Mapping(nested)) = map_get(map, section) else {
        return;
    };
    let Some(Value::Sequence(items)) = map_get(nested, field) else {
        return;
    };
    for item in items {
        if let Some(text) = item.as_str() {
            if let Some(message) = check_item(text) {
                out.push(cfg_diag(id, message, rel));
            }
        }
    }
}

fn check_language_name(text: &str) -> Option<String> {
    if text.eq_ignore_ascii_case("auto") {
        return None;
    }
    match normalize_language_name(text).parse::<Language>() {
        Ok(_) => None,
        Err(_) => Some(format!("invalid language name '{text}'")),
    }
}

fn check_exclude_pattern(text: &str) -> Option<String> {
    if crate::project::scanner::valid_exclude_pattern(text) {
        None
    } else {
        Some(format!("invalid exclude pattern '{text}'"))
    }
}

fn check_exceptions(value: Option<&Value>, rel: &str, out: &mut Vec<Diagnostic>) {
    let Some(Value::Sequence(items)) = value else {
        return;
    };
    for item in items {
        let Some(map) = item.as_mapping() else {
            out.push(cfg_diag("CFG008", "exception entry must be a mapping", rel));
            continue;
        };
        check_unknown_fields(map, EXCEPTION_KEYS, rel, out);
        for required in ["rule_id", "reason", "owner"] {
            match map_get(map, required).and_then(Value::as_str) {
                Some(s) if !s.trim().is_empty() => {}
                _ => out.push(cfg_diag(
                    "CFG008",
                    format!("exception missing required field '{required}'"),
                    rel,
                )),
            }
        }
    }
}

fn validate_config_value(map: &Mapping, rel: &str, out: &mut Vec<Diagnostic>) {
    validate_version(map, CONFIG_VERSION, rel, out);
    check_unknown_fields(map, CONFIG_KEYS, rel, out);
    check_section(map, "project", PROJECT_KEYS, rel, out);
    check_section(map, "detection", DETECTION_KEYS, rel, out);
    check_section(map, "paths", PATHS_KEYS, rel, out);
    check_section(map, "agents", AGENTS_KEYS, rel, out);
    check_section(map, "workflow", WORKFLOW_SETTINGS_KEYS, rel, out);
    check_exceptions(map_get(map, "exceptions"), rel, out);

    if let Some(Value::Mapping(tools)) = map_get(map, "tools") {
        check_unknown_fields(tools, TOOLS_KEYS, rel, out);
    }

    if let Some(Value::Mapping(project)) = map_get(map, "project") {
        match map_get(project, "languages") {
            Some(Value::String(text)) => {
                if let Some(message) = check_language_name(text) {
                    out.push(cfg_diag("CFG004", message, rel));
                }
            }
            Some(Value::Sequence(items)) => {
                for item in items {
                    if let Some(text) = item.as_str() {
                        if let Some(message) = check_language_name(text) {
                            out.push(cfg_diag("CFG004", message, rel));
                        }
                    } else {
                        out.push(cfg_diag("CFG004", "language entry must be a string", rel));
                    }
                }
            }
            Some(_) => out.push(cfg_diag(
                "CFG004",
                "project.languages must be 'auto' or a list of language names",
                rel,
            )),
            None => {}
        }
    }

    check_string_list(
        map,
        "detection",
        "supported",
        rel,
        "CFG004",
        check_language_name,
        out,
    );
    check_string_list(
        map,
        "paths",
        "exclude",
        rel,
        "CFG005",
        check_exclude_pattern,
        out,
    );
}

fn validate_policies_value(map: &Mapping, rel: &str, out: &mut Vec<Diagnostic>) {
    validate_version(map, POLICIES_VERSION, rel, out);
    check_unknown_fields(map, POLICIES_KEYS, rel, out);
    check_section(map, "architecture", ARCHITECTURE_KEYS, rel, out);
    check_section(map, "invariants", INVARIANTS_KEYS, rel, out);
    check_section(map, "complexity", COMPLEXITY_KEYS, rel, out);
    check_section(map, "git", GIT_POLICY_KEYS, rel, out);
    check_section(map, "documentation", DOCUMENTATION_KEYS, rel, out);
    check_section(map, "security", SECURITY_KEYS, rel, out);
    check_section(map, "kaizen", KAIZEN_KEYS, rel, out);
    check_exceptions(map_get(map, "exceptions"), rel, out);

    check_string_list(
        map,
        "complexity",
        "exclusions",
        rel,
        "CFG005",
        check_exclude_pattern,
        out,
    );
    check_string_list(
        map,
        "git",
        "prohibited_files",
        rel,
        "CFG005",
        check_exclude_pattern,
        out,
    );
}

fn valid_task_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn validate_workflow_value(map: &Mapping, rel: &str, out: &mut Vec<Diagnostic>) {
    validate_version(map, WORKFLOW_VERSION, rel, out);
    check_unknown_fields(map, &["version", "workflows"], rel, out);
    let Some(Value::Mapping(workflows)) = map_get(map, "workflows") else {
        return;
    };
    for (name, def) in workflows {
        let workflow_name = name.as_str().unwrap_or("<invalid>");
        let Some(def_map) = def.as_mapping() else {
            out.push(cfg_diag(
                "CFG002",
                format!("workflow '{workflow_name}' must be a mapping"),
                rel,
            ));
            continue;
        };
        check_unknown_fields(def_map, &["tasks"], rel, out);
        if let Some(Value::Sequence(tasks)) = map_get(def_map, "tasks") {
            for task in tasks {
                match task.as_str() {
                    Some(name) if valid_task_name(name) => {}
                    Some(name) => out.push(cfg_diag(
                        "CFG007",
                        format!("invalid workflow task name '{name}'"),
                        rel,
                    )),
                    None => out.push(cfg_diag(
                        "CFG007",
                        "workflow task name must be a string",
                        rel,
                    )),
                }
            }
        }
    }
}

fn validate_baseline_file(root: &Path, out: &mut Vec<Diagnostic>) {
    let rel = BASELINE_FILE;
    let path = root.join(rel);
    if !path.is_file() {
        return;
    }
    let Ok(text) = fs::read_to_string(&path) else {
        out.push(cfg_diag("CFG002", "cannot read baseline.json", rel));
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        out.push(cfg_diag("CFG002", "invalid baseline JSON", rel));
        return;
    };
    let Some(map) = value.as_object() else {
        out.push(cfg_diag("CFG002", "baseline must be a JSON object", rel));
        return;
    };
    match map.get("version").and_then(|v| v.as_u64()) {
        Some(1) => {}
        Some(other) => out.push(cfg_diag(
            "CFG001",
            format!("unsupported baseline.json schema version {other}; expected 1"),
            rel,
        )),
        None => out.push(cfg_diag(
            "CFG001",
            "missing or invalid baseline.json schema version; expected 1",
            rel,
        )),
    }
    let Ok(baseline) = serde_json::from_value::<Baseline>(value) else {
        out.push(cfg_diag(
            "CFG006",
            "baseline entries do not match the v1 schema",
            rel,
        ));
        return;
    };
    for entry in &baseline.entries {
        let valid_fingerprint = entry.fingerprint.len() == 32
            && entry.fingerprint.chars().all(|c| c.is_ascii_hexdigit());
        if !valid_fingerprint {
            out.push(cfg_diag(
                "CFG006",
                format!(
                    "invalid fingerprint '{}' for rule '{}'",
                    entry.fingerprint, entry.rule_id
                ),
                rel,
            ));
        }
        if entry.rule_id.trim().is_empty() || entry.path.trim().is_empty() {
            out.push(cfg_diag(
                "CFG006",
                "baseline entry requires non-empty rule_id and path",
                rel,
            ));
        }
        if entry.path.contains('\\') || entry.path.starts_with('/') {
            out.push(cfg_diag(
                "CFG006",
                format!(
                    "baseline path '{}' is not a relative POSIX path",
                    entry.path
                ),
                rel,
            ));
        }
    }
}
