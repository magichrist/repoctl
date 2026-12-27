//! JavaScript language adapter and shared JS/TS descriptor helpers.

use std::path::{Path, PathBuf};

use crate::config::schema::Config;
use crate::model::{Language, Package, Project, Requirement, Task, TaskKind, Tool};

pub(crate) struct Capability {
    pub(crate) tool: Tool,
    pub(crate) kind: TaskKind,
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) cwd: String,
    pub(crate) unavailable_reason: Option<String>,
}

pub(crate) fn into_task(cap: Capability) -> Task {
    if let Some(reason) = cap.unavailable_reason {
        let mut task = Task::skipped(cap.id, cap.kind, cap.label, cap.tool.language, reason);
        task.cwd = Some(cap.cwd);
        task.requirement = Requirement::Unavailable;
        task.tool = Some(cap.tool);
        task
    } else {
        let command = std::iter::once(cap.tool.command.clone())
            .chain(cap.tool.args.clone())
            .collect();
        Task::new(
            cap.id,
            cap.kind,
            cap.label,
            command,
            Some(cap.cwd),
            cap.tool.requirement,
            cap.tool.language,
            Some(cap.tool),
        )
    }
}

pub fn tools(project: &Project, config: &Config) -> Vec<Tool> {
    build_js_ts(project, config, Language::JavaScript)
        .into_iter()
        .map(|c| c.tool)
        .collect()
}

pub fn tasks(project: &Project, config: &Config) -> Vec<Task> {
    build_js_ts(project, config, Language::JavaScript)
        .into_iter()
        .map(into_task)
        .collect()
}

pub(crate) fn packages_for(project: &Project, language: Language) -> Vec<Package> {
    let found: Vec<Package> = project
        .packages
        .iter()
        .filter(|p| p.language == language)
        .cloned()
        .collect();
    if !found.is_empty() {
        return found;
    }
    vec![Package {
        root: ".".to_string(),
        name: project.name.clone(),
        language,
        manifest: String::new(),
        lockfile: None,
        package_manager: None,
        toolchain: None,
        source_roots: Vec::new(),
        test_roots: Vec::new(),
        dependencies: Vec::new(),
        workspace: None,
    }]
}

pub(crate) fn posix(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

pub(crate) fn package_cwd(pkg: &Package) -> String {
    let root = posix(&pkg.root).trim_end_matches('/').to_string();
    if root.is_empty() || root == "." {
        ".".to_string()
    } else {
        root
    }
}

pub(crate) fn relative_roots(pkg: &Package, roots: &[String], default_dot: bool) -> Vec<String> {
    let cwd = package_cwd(pkg);
    let prefix = if cwd == "." {
        String::new()
    } else {
        format!("{cwd}/")
    };
    let mut out = Vec::new();
    for raw in roots {
        let norm = posix(raw).trim_end_matches('/').to_string();
        if norm.is_empty() || norm == "." || Path::new(&norm).is_absolute() {
            continue;
        }
        let rel = if !prefix.is_empty() && norm.starts_with(&prefix) {
            norm[prefix.len()..].to_string()
        } else {
            norm
        };
        if rel.is_empty() || rel == "." || out.contains(&rel) {
            continue;
        }
        out.push(rel);
    }
    if out.is_empty() && default_dot {
        out.push(".".to_string());
    }
    out
}

pub(crate) fn select(config: &Config, language: Language, key: &str, default: &str) -> String {
    config
        .tools
        .for_language(language)
        .get(key)
        .unwrap_or(default)
        .trim()
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn tool(
    language: Language,
    name: impl Into<String>,
    command: impl Into<String>,
    args: Vec<String>,
    requirement: Requirement,
    purpose: impl Into<String>,
    install_hint: impl Into<String>,
) -> Tool {
    Tool {
        name: name.into(),
        command: command.into(),
        args,
        version_args: None,
        requirement,
        language: Some(language),
        purpose: purpose.into(),
        install_hint: install_hint.into(),
    }
}

pub(crate) fn make_cap(
    package: &Package,
    language: Language,
    suffix: &str,
    kind: TaskKind,
    label: impl Into<String>,
    selected: Tool,
) -> Capability {
    let cwd = package_cwd(package);
    Capability {
        tool: selected,
        kind,
        id: format!("{}:{}:{suffix}", language.as_str(), cwd),
        label: label.into(),
        cwd,
        unavailable_reason: None,
    }
}

pub(crate) fn unavailable(
    cap: &mut Capability,
    reason: impl Into<String>,
    supported: &[&str],
    configured: &str,
) {
    cap.tool.requirement = Requirement::Unavailable;
    cap.tool.args.clear();
    cap.unavailable_reason = Some(format!(
        "{} (supported: {}; received '{configured}')",
        reason.into(),
        supported.join(", ")
    ));
}

fn manifest_path(project: &Project, pkg: &Package) -> PathBuf {
    let raw = if pkg.manifest.trim().is_empty() {
        "package.json"
    } else {
        &pkg.manifest
    };
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    let root = package_cwd(pkg);
    let normalized = posix(raw);
    if root == "." || normalized == root || normalized.starts_with(&format!("{root}/")) {
        project.root.join(normalized)
    } else {
        project.root.join(root).join(normalized)
    }
}

fn read_package_json(project: &Project, pkg: &Package) -> Option<serde_json::Value> {
    let content = std::fs::read_to_string(manifest_path(project, pkg)).ok()?;
    serde_json::from_str(&content).ok()
}

fn json_object_keys(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_object())
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default()
}

fn scripts_text(value: &serde_json::Value) -> String {
    value
        .get("scripts")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.values()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

/// Relative path from a package directory to a repo-root-relative file.
pub(crate) fn relative_path_from_package(pkg_cwd: &str, target: &str) -> String {
    if pkg_cwd == "." {
        return posix(target);
    }
    let depth = pkg_cwd.split('/').filter(|s| !s.is_empty()).count();
    format!("{}{}", "../".repeat(depth), posix(target))
}

/// Detect the configured or inferred JS/TS test runner.
fn resolve_tester(
    project: &Project,
    pkg: &Package,
    language: Language,
    configured: &str,
) -> String {
    if configured != "auto" {
        return configured.to_string();
    }

    let mut deps = pkg.dependencies.clone();
    let mut scripts = String::new();
    let mut pkg_manager = pkg.package_manager.clone().unwrap_or_default();
    if let Some(manifest) = read_package_json(project, pkg) {
        for key in ["dependencies", "devDependencies", "peerDependencies"] {
            deps.extend(json_object_keys(&manifest, key));
        }
        scripts = scripts_text(&manifest);
        if pkg_manager.is_empty() {
            pkg_manager = manifest
                .get("packageManager")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
        }
    }

    let haystack = format!("{} {}", deps.join(" "), scripts).to_lowercase();
    if haystack.contains("vitest") {
        return "vitest".to_string();
    }
    if haystack.contains("jest") {
        return "jest".to_string();
    }
    if haystack.contains("mocha") {
        return "mocha".to_string();
    }
    if haystack.contains("node --test") || haystack.contains("node:test") {
        return "node-test".to_string();
    }

    // No framework found: use Node's built-in runner rather than executing
    // arbitrary project-defined test scripts.
    let _ = (language, &pkg_manager);
    "node-test".to_string()
}

fn local_vitest(project: &Project, pkg: &Package) -> Option<String> {
    let cwd = package_cwd(pkg);
    if cwd == "." && project.root.join("node_modules/.bin/vitest").is_file() {
        return Some("./node_modules/.bin/vitest".to_string());
    }
    if project
        .root
        .join(&cwd)
        .join("node_modules/.bin/vitest")
        .is_file()
    {
        return Some("./node_modules/.bin/vitest".to_string());
    }
    if cwd != "." && project.root.join("node_modules/.bin/vitest").is_file() {
        return Some(relative_path_from_package(&cwd, "node_modules/.bin/vitest"));
    }
    None
}

fn detect_package_manager(project: &Project, pkg: &Package) -> &'static str {
    let mut hints = Vec::new();
    if let Some(pm) = pkg.package_manager.as_deref() {
        hints.push(pm.to_lowercase());
    }
    if let Some(lock) = pkg.lockfile.as_deref() {
        hints.push(posix(lock).to_lowercase());
    }
    for ws in &project.workspaces {
        hints.push(ws.kind.to_lowercase());
    }
    if let Some(manifest) = read_package_json(project, pkg) {
        if let Some(pm) = manifest.get("packageManager").and_then(|v| v.as_str()) {
            hints.push(pm.to_lowercase());
        }
    }
    let joined = hints.join(" ");
    if joined.contains("pnpm") {
        "pnpm"
    } else if joined.contains("yarn") {
        "yarn"
    } else if joined.contains("bun") {
        "bun"
    } else {
        "npm"
    }
}

fn audit_cap(
    pkg: &Package,
    language: Language,
    selected: &str,
    default_pm: &str,
) -> (Capability, bool) {
    let label = format!(
        "{} dependency audit{}",
        language,
        if pkg.root == "." {
            String::new()
        } else {
            format!(" ({})", pkg.root)
        }
    );
    let (pm_name, command, args, hint) = match selected {
        "auto" => match default_pm {
            "pnpm" => ("pnpm-audit", "pnpm", vec!["audit".to_string()], "Install pnpm."),
            "yarn" => ("yarn-audit", "yarn", vec!["audit".to_string()], "Install yarn."),
            "bun" => ("bun-audit", "bun", vec!["audit".to_string()], "Install bun."),
            _ => (
                "npm-audit",
                "npm",
                vec!["audit".to_string(), "--audit-level=high".to_string()],
                "Install npm (bundled with Node.js).",
            ),
        },
        "npm-audit" | "npm" => (
            "npm-audit",
            "npm",
            vec!["audit".to_string(), "--audit-level=high".to_string()],
            "Install npm (bundled with Node.js).",
        ),
        "pnpm-audit" | "pnpm" => (
            "pnpm-audit",
            "pnpm",
            vec!["audit".to_string()],
            "Install pnpm.",
        ),
        "yarn-audit" | "yarn" => (
            "yarn-audit",
            "yarn",
            vec!["audit".to_string()],
            "Install yarn.",
        ),
        "bun-audit" | "bun" => (
            "bun-audit",
            "bun",
            vec!["audit".to_string()],
            "Install bun.",
        ),
        "none" | "off" | "disabled" => (
            "dependency-audit-disabled",
            "",
            Vec::new(),
            "Remove dependency_audit=none to enable the optional audit.",
        ),
        other => (
            other,
            other,
            Vec::new(),
            "Configure dependency_audit as 'auto', 'npm-audit', 'pnpm-audit', 'yarn-audit', 'bun-audit', or 'none'.",
        ),
    };
    let requirement = if selected == "auto"
        || matches!(
            selected,
            "npm-audit"
                | "npm"
                | "pnpm-audit"
                | "pnpm"
                | "yarn-audit"
                | "yarn"
                | "bun-audit"
                | "bun"
        ) {
        Requirement::Optional
    } else {
        Requirement::Unavailable
    };
    let purpose = format!("Audit {} dependencies", language);
    let mut cap = make_cap(
        pkg,
        language,
        "dependency-audit",
        TaskKind::DependencyAudit,
        label,
        tool(language, pm_name, command, args, requirement, purpose, hint),
    );
    match selected {
        "none" | "off" | "disabled" => {
            cap.unavailable_reason = Some("Dependency audit disabled by configuration".to_string());
            (cap, false)
        }
        other if requirement == Requirement::Unavailable => {
            unavailable(
                &mut cap,
                format!(
                    "Unknown configured {} dependency auditor '{selected}'",
                    language
                ),
                &[
                    "auto",
                    "npm-audit",
                    "pnpm-audit",
                    "yarn-audit",
                    "bun-audit",
                    "none",
                ],
                other,
            );
            (cap, false)
        }
        _ => (cap, true),
    }
}

pub(crate) fn build_js_ts(
    project: &Project,
    config: &Config,
    language: Language,
) -> Vec<Capability> {
    let mut caps = Vec::new();
    for pkg in packages_for(project, language) {
        let source_roots = relative_roots(&pkg, &pkg.source_roots, true);
        let label_suffix = if pkg.root == "." {
            String::new()
        } else {
            format!(" ({})", pkg.root)
        };

        // Formatter (non-mutating check).
        let formatter = select(config, language, "formatter", "prettier");
        let mut cap = make_cap(
            &pkg,
            language,
            "format-check",
            TaskKind::FormatCheck,
            format!("{language} format check{label_suffix}"),
            match formatter.as_str() {
                "prettier" => tool(
                    language,
                    "prettier",
                    "prettier",
                    ["--check"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Check formatting with Prettier",
                    "Install prettier (e.g. `npm install -D prettier`).",
                ),
                "biome" => tool(
                    language,
                    "biome",
                    "biome",
                    ["format"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Check formatting with Biome",
                    "Install @biomejs/biome (e.g. `npm install -D @biomejs/biome`).",
                ),
                other => tool(
                    language,
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured formatter",
                    "Configure formatter as 'prettier' or 'biome'.",
                ),
            },
        );
        if !matches!(formatter.as_str(), "prettier" | "biome") {
            unavailable(
                &mut cap,
                format!("Unknown configured {language} formatter '{formatter}'"),
                &["prettier", "biome"],
                &formatter,
            );
        }
        caps.push(cap);

        // Linter.
        let linter = select(config, language, "linter", "eslint");
        let mut cap = make_cap(
            &pkg,
            language,
            "lint",
            TaskKind::Lint,
            format!("{language} lint{label_suffix}"),
            match linter.as_str() {
                "eslint" => tool(
                    language,
                    "eslint",
                    "eslint",
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint with ESLint",
                    "Install eslint (e.g. `npm install -D eslint`).",
                ),
                "biome" => tool(
                    language,
                    "biome",
                    "biome",
                    ["lint"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    Requirement::Required,
                    "Lint with Biome",
                    "Install @biomejs/biome (e.g. `npm install -D @biomejs/biome`).",
                ),
                "standard" => tool(
                    language,
                    "standard",
                    "standard",
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint with StandardJS",
                    "Install standard (e.g. `npm install -D standard`).",
                ),
                other => tool(
                    language,
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured linter",
                    "Configure linter as 'eslint', 'biome', or 'standard'.",
                ),
            },
        );
        if !matches!(linter.as_str(), "eslint" | "biome" | "standard") {
            unavailable(
                &mut cap,
                format!("Unknown configured {language} linter '{linter}'"),
                &["eslint", "biome", "standard"],
                &linter,
            );
        }
        caps.push(cap);

        // Test runner.
        let tester = select(config, language, "tester", "auto");
        let resolved_tester = resolve_tester(project, &pkg, language, &tester);
        let mut cap = make_cap(
            &pkg,
            language,
            "test",
            TaskKind::UnitTests,
            format!("{language} tests{label_suffix}"),
            match resolved_tester.as_str() {
                "vitest" => {
                    let command =
                        local_vitest(project, &pkg).unwrap_or_else(|| "vitest".to_string());
                    tool(
                        language,
                        "vitest",
                        command,
                        vec!["run".to_string()],
                        Requirement::Required,
                        "Run tests with Vitest",
                        "Install vitest (e.g. `npm install -D vitest`).",
                    )
                }
                "jest" => tool(
                    language,
                    "jest",
                    "jest",
                    Vec::new(),
                    Requirement::Required,
                    "Run tests with Jest",
                    "Install jest (e.g. `npm install -D jest`).",
                ),
                "mocha" => tool(
                    language,
                    "mocha",
                    "mocha",
                    Vec::new(),
                    Requirement::Required,
                    "Run tests with Mocha",
                    "Install mocha (e.g. `npm install -D mocha`).",
                ),
                "node-test" | "node --test" => tool(
                    language,
                    "node-test",
                    "node",
                    vec!["--test".to_string()],
                    Requirement::Required,
                    "Run tests with the Node.js built-in test runner",
                    "Install Node.js 18 or newer.",
                ),
                other => tool(
                    language,
                    other,
                    other,
                    Vec::new(),
                    Requirement::Unavailable,
                    "Unknown configured test runner",
                    "Configure tester as 'auto', 'vitest', 'jest', 'mocha', or 'node-test'.",
                ),
            },
        );
        if !matches!(
            resolved_tester.as_str(),
            "vitest" | "jest" | "mocha" | "node-test" | "node --test"
        ) {
            unavailable(
                &mut cap,
                format!("Unknown configured {language} test runner '{tester}'"),
                &["auto", "vitest", "jest", "mocha", "node-test"],
                &tester,
            );
        }
        caps.push(cap);

        // JavaScript has no type checking by default (plan 04); report it as
        // explicitly unavailable rather than silently omitting the capability.
        if language == Language::JavaScript {
            let mut tc = make_cap(
                &pkg,
                language,
                "typecheck",
                TaskKind::Typecheck,
                format!("javascript typecheck{label_suffix}"),
                tool(
                    language,
                    "unavailable",
                    "",
                    Vec::new(),
                    Requirement::Unavailable,
                    "JavaScript type checking is not configured by default",
                    "Use TypeScript or configure a TypeScript package for type checking.",
                ),
            );
            tc.unavailable_reason = Some(
                "JavaScript type checking unavailable by default (use the TypeScript adapter)."
                    .into(),
            );
            caps.push(tc);
        }

        // Optional explicitly configured security scanner.
        if let Some(security) = config.tools.for_language(language).get("security") {
            let security = security.trim();
            let (kind, suffix, name, command, args, hint) = match security {
                "semgrep" => (
                    TaskKind::SecurityAudit,
                    "security-audit",
                    "semgrep",
                    "semgrep",
                    vec!["scan", "--error", "--quiet"]
                        .into_iter()
                        .chain(source_roots.iter().map(String::as_str))
                        .map(str::to_string)
                        .collect(),
                    "Install semgrep (e.g. `pip install semgrep`).",
                ),
                "gitleaks" => (
                    TaskKind::SecretScan,
                    "secret-scan",
                    "gitleaks",
                    "gitleaks",
                    vec![
                        "detect".to_string(),
                        "--no-banner".to_string(),
                        "--redact".to_string(),
                    ],
                    "Install gitleaks (https://github.com/gitleaks/gitleaks).",
                ),
                "none" | "off" | "disabled" => (
                    TaskKind::SecurityAudit,
                    "security-audit",
                    "security-disabled",
                    "",
                    Vec::new(),
                    "Remove the security setting to enable optional scanning.",
                ),
                other => (
                    TaskKind::SecurityAudit,
                    "security-audit",
                    other,
                    other,
                    Vec::new(),
                    "Configure security as 'semgrep', 'gitleaks', or 'none'.",
                ),
            };
            let requirement = match security {
                "semgrep" | "gitleaks" => Requirement::Optional,
                _ => Requirement::Unavailable,
            };
            let mut cap = make_cap(
                &pkg,
                language,
                suffix,
                kind,
                format!("{language} {suffix}{label_suffix}"),
                tool(
                    language,
                    name,
                    command,
                    args,
                    requirement,
                    format!("Optional {language} security scan"),
                    hint,
                ),
            );
            match security {
                "semgrep" | "gitleaks" => {}
                "none" | "off" | "disabled" => {
                    cap.unavailable_reason =
                        Some("Security scan disabled by configuration".to_string());
                }
                other => unavailable(
                    &mut cap,
                    format!("Unknown configured {language} security scanner '{other}'"),
                    &["semgrep", "gitleaks", "none"],
                    other,
                ),
            }
            caps.push(cap);
        }

        // Optional dependency audit.
        let audit = select(config, language, "dependency_audit", "auto");
        let pm = detect_package_manager(project, &pkg);
        let (cap, _enabled) = audit_cap(&pkg, language, &audit, pm);
        caps.push(cap);
    }
    caps
}
