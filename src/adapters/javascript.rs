//! JavaScript language adapter: prettier/eslint/vest task descriptors.

use std::path::Path;

use crate::config::schema::Config;
use crate::model::{Language, Package, Project, Requirement, Task, TaskKind, Tool};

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

/// Create tasks for JavaScript/TypeScript detected only via source files (no
/// package manifest). Uses default tools from config and the given source roots.
pub(crate) fn source_tasks(
    _project: &Project,
    config: &Config,
    language: Language,
    source_roots: &[String],
) -> Vec<Task> {
    let mut tasks = Vec::new();
    let cwd = ".".to_string();
    let label_suffix = String::new();

    let pkg = Package {
        root: cwd.clone(),
        name: _project.name.clone(),
        language,
        manifest: String::new(),
        lockfile: None,
        package_manager: None,
        toolchain: None,
        source_roots: source_roots.to_vec(),
        test_roots: Vec::new(),
        dependencies: Vec::new(),
        workspace: None,
    };

    // Helper to build a Tool directly.
    let mk_tool = |name: &str,
                   command: &str,
                   args: Vec<String>,
                   requirement: Requirement,
                   purpose: &str,
                   hint: &str|
     -> Tool {
        Tool {
            name: name.to_string(),
            command: command.to_string(),
            args,
            version_args: None,
            requirement,
            language: Some(language),
            purpose: purpose.to_string(),
            install_hint: hint.to_string(),
        }
    };

    // Formatter (non-mutating check).
    let formatter = select(config, language, "formatter", "prettier");
    let mut cap = make_cap(
        &pkg,
        language,
        "format-check",
        TaskKind::FormatCheck,
        format!("JavaScript format check{label_suffix}"),
        match formatter.as_str() {
            "prettier" => mk_tool(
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
            "biome" => mk_tool(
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
            other => mk_tool(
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
            format!("Unknown configured JavaScript formatter '{formatter}'"),
            &["prettier", "biome"],
            &formatter,
        );
    }
    tasks.push(into_task(cap));

    // Linter.
    let linter = select(config, language, "linter", "eslint");
    let mut cap = make_cap(
        &pkg,
        language,
        "lint",
        TaskKind::Lint,
        format!("JavaScript lint{label_suffix}"),
        match linter.as_str() {
            "eslint" => mk_tool(
                "eslint",
                "eslint",
                source_roots.to_vec(),
                Requirement::Required,
                "Lint with ESLint",
                "Install eslint (e.g. `npm install -D eslint`).",
            ),
            "biome" => mk_tool(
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
            "standard" => mk_tool(
                "standard",
                "standard",
                source_roots.to_vec(),
                Requirement::Required,
                "Lint with StandardJS",
                "Install standard (e.g. `npm install -D standard`).",
            ),
            other => mk_tool(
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
            format!("Unknown configured JavaScript linter '{linter}'"),
            &["eslint", "biome", "standard"],
            &linter,
        );
    }
    tasks.push(into_task(cap));

    // Test runner.
    let tester = select(config, language, "tester", "auto");
    let resolved_tester = if tester == "auto" {
        if which::which("vitest").is_ok() {
            "vitest".to_string()
        } else if which::which("jest").is_ok() {
            "jest".to_string()
        } else {
            "node-test".to_string()
        }
    } else {
        tester.clone()
    };
    let mut cap = make_cap(
        &pkg,
        language,
        "test",
        TaskKind::UnitTests,
        format!("JavaScript tests{label_suffix}"),
        match resolved_tester.as_str() {
            "vitest" => mk_tool(
                "vitest",
                "vitest",
                vec!["run".to_string()],
                Requirement::Required,
                "Run tests with Vitest",
                "Install vitest (e.g. `npm install -D vitest`).",
            ),
            "jest" => mk_tool(
                "jest",
                "jest",
                Vec::new(),
                Requirement::Required,
                "Run tests with Jest",
                "Install jest (e.g. `npm install -D jest`).",
            ),
            "mocha" => mk_tool(
                "mocha",
                "mocha",
                Vec::new(),
                Requirement::Required,
                "Run tests with Mocha",
                "Install mocha (e.g. `npm install -D mocha`).",
            ),
            "node-test" | "node --test" => mk_tool(
                "node-test",
                "node",
                vec!["--test".to_string()],
                Requirement::Required,
                "Run tests with the Node.js built-in test runner",
                "Install Node.js 18 or newer.",
            ),
            other => mk_tool(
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
            format!("Unknown configured JavaScript test runner '{tester}'"),
            &["auto", "vitest", "jest", "mocha", "node-test"],
            &tester,
        );
    }
    tasks.push(into_task(cap));

    tasks
}

pub(crate) fn packages_for(project: &Project, language: Language) -> Vec<Package> {
    project
        .packages
        .iter()
        .filter(|p| p.language == language)
        .cloned()
        .collect()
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

pub(crate) fn relative_path_from_package(pkg_cwd: &str, path: &str) -> String {
    if pkg_cwd == "." || pkg_cwd.is_empty() {
        path.to_string()
    } else {
        format!("{pkg_cwd}/{path}")
    }
}

fn manifest_test_runner(project: &Project, pkg: &Package) -> Option<String> {
    for dep in &pkg.dependencies {
        match dep.as_str() {
            "vitest" => return Some("vitest".to_string()),
            "jest" | "@jest/core" => return Some("jest".to_string()),
            "mocha" => return Some("mocha".to_string()),
            _ => {}
        }
    }
    let manifest = if pkg.manifest.is_empty() {
        "package.json".to_string()
    } else {
        pkg.manifest.clone()
    };
    let path = project.root.join(&manifest);
    let content = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    if let Some(test_script) = json
        .get("scripts")
        .and_then(|s| s.get("test"))
        .and_then(|v| v.as_str())
    {
        let s = test_script.to_lowercase();
        if s.contains("vitest") {
            return Some("vitest".to_string());
        }
        if s.contains("jest") {
            return Some("jest".to_string());
        }
        if s.contains("mocha") {
            return Some("mocha".to_string());
        }
    }
    for key in ["devDependencies", "dependencies"] {
        if let Some(deps) = json.get(key).and_then(|v| v.as_object()) {
            if deps.contains_key("vitest") {
                return Some("vitest".to_string());
            }
            if deps.contains_key("jest") || deps.contains_key("@jest/core") {
                return Some("jest".to_string());
            }
            if deps.contains_key("mocha") {
                return Some("mocha".to_string());
            }
        }
    }
    None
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

pub(crate) fn tool(
    language: Language,
    command: impl Into<String>,
    args: Vec<String>,
    requirement: Requirement,
    purpose: impl Into<String>,
    install_hint: impl Into<String>,
) -> Tool {
    let command_str = command.into();
    Tool {
        name: command_str.clone(),
        command: command_str,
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

pub(crate) fn detect_package_manager(_project: &Project, pkg: &Package) -> String {
    match pkg.lockfile.as_deref() {
        Some("package-lock.json") => "npm".to_string(),
        Some("pnpm-lock.yaml") => "pnpm".to_string(),
        Some("yarn.lock") => "yarn".to_string(),
        Some("bun.lockb") => "bun".to_string(),
        _ => "npm".to_string(),
    }
}

pub(crate) fn audit_cap(
    pkg: &Package,
    language: Language,
    audit: &str,
    pm: &str,
) -> (Capability, bool) {
    let (cmd, args, tool_name) = match audit {
        "npm-audit" => (
            "npm".to_string(),
            vec!["audit".to_string(), "--audit-level=high".to_string()],
            "npm-audit".to_string(),
        ),
        "npm" => match pm {
            "pnpm" => (
                "pnpm".to_string(),
                vec!["audit".to_string()],
                "pnpm-audit".to_string(),
            ),
            "yarn" => (
                "yarn".to_string(),
                vec!["audit".to_string()],
                "yarn-audit".to_string(),
            ),
            "bun" => (
                "bun".to_string(),
                vec!["audit".to_string()],
                "bun-audit".to_string(),
            ),
            _ => (
                "npm".to_string(),
                vec!["audit".to_string(), "--audit-level=high".to_string()],
                "npm-audit".to_string(),
            ),
        },
        "pnpm-audit" | "pnpm" => (
            "pnpm".to_string(),
            vec!["audit".to_string()],
            "pnpm-audit".to_string(),
        ),
        "yarn-audit" | "yarn" => (
            "yarn".to_string(),
            vec!["audit".to_string()],
            "yarn-audit".to_string(),
        ),
        "bun-audit" | "bun" => (
            "bun".to_string(),
            vec!["audit".to_string()],
            "bun-audit".to_string(),
        ),
        "auto" => match pm {
            "pnpm" => (
                "pnpm".to_string(),
                vec!["audit".to_string()],
                "pnpm-audit".to_string(),
            ),
            "yarn" => (
                "yarn".to_string(),
                vec!["audit".to_string()],
                "yarn-audit".to_string(),
            ),
            "bun" => (
                "bun".to_string(),
                vec!["audit".to_string()],
                "bun-audit".to_string(),
            ),
            _ => (
                "npm".to_string(),
                vec!["audit".to_string(), "--audit-level=high".to_string()],
                "npm-audit".to_string(),
            ),
        },
        _ => (
            "npm".to_string(),
            vec!["audit".to_string(), "--audit-level=high".to_string()],
            "npm-audit".to_string(),
        ),
    };
    let cwd = package_cwd(pkg);
    let label_suffix = if pkg.root == "." {
        String::new()
    } else {
        format!(" ({})", pkg.root)
    };
    (
        Capability {
            tool: Tool {
                name: tool_name,
                command: cmd,
                args,
                version_args: None,
                requirement: Requirement::Optional,
                language: Some(language),
                purpose: format!("{language} dependency audit"),
                install_hint: "Install the configured package manager (npm/pnpm/yarn/bun)."
                    .to_string(),
            },
            kind: TaskKind::DependencyAudit,
            id: format!("{}:{cwd}:dependency-audit", language.as_str()),
            label: format!("{language} dependency audit{label_suffix}"),
            cwd,
            unavailable_reason: None,
        },
        true,
    )
}

pub(crate) fn into_task(cap: Capability) -> Task {
    if let Some(reason) = cap.unavailable_reason {
        let mut task = Task::skipped(
            cap.id,
            cap.kind,
            cap.label,
            Some(cap.tool.language.unwrap_or(Language::JavaScript)),
            reason,
        );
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

pub(crate) fn build_js_ts(
    project: &Project,
    config: &Config,
    language: Language,
) -> Vec<Capability> {
    let mut caps = Vec::new();
    for pkg in packages_for(project, language) {
        let source_roots = relative_roots(&pkg, &pkg.source_roots, true);
        let _test_roots = relative_roots(&pkg, &pkg.test_roots, false);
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
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint with ESLint",
                    "Install eslint (e.g. `npm install -D eslint`).",
                ),
                "biome" => tool(
                    language,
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
                    source_roots.clone(),
                    Requirement::Required,
                    "Lint with StandardJS",
                    "Install standard (e.g. `npm install -D standard`).",
                ),
                other => tool(
                    language,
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

        // Type check — JavaScript has no native type checking.
        let mut cap = make_cap(
            &pkg,
            language,
            "typecheck",
            TaskKind::Typecheck,
            format!("{language} type check{label_suffix}"),
            tool(
                language,
                "unavailable",
                Vec::new(),
                Requirement::Unavailable,
                "JavaScript type checking is not available",
                "Use TypeScript or configure a TypeScript package for type checking.",
            ),
        );
        cap.unavailable_reason = Some("JavaScript type checking unavailable".to_string());
        caps.push(cap);

        // Test runner.
        let tester = select(config, language, "tester", "auto");
        let local_vitest = project.root.join("node_modules/.bin/vitest");
        let manifest_runner = manifest_test_runner(project, &pkg);
        let resolved_tester = if tester == "auto" {
            if local_vitest.is_file() {
                "vitest".to_string()
            } else if let Some(r) = manifest_runner.clone() {
                r
            } else if which::which("vitest").is_ok() {
                "vitest".to_string()
            } else if which::which("jest").is_ok() {
                "jest".to_string()
            } else {
                "node-test".to_string()
            }
        } else {
            tester.clone()
        };
        let vitest_cmd = if tester == "auto" && local_vitest.is_file() {
            "./node_modules/.bin/vitest".to_string()
        } else {
            "vitest".to_string()
        };
        let mut cap = make_cap(
            &pkg,
            language,
            "test",
            TaskKind::UnitTests,
            format!("{language} tests{label_suffix}"),
            match resolved_tester.as_str() {
                "vitest" => tool(
                    language,
                    vitest_cmd.as_str(),
                    vec!["run".to_string()],
                    Requirement::Required,
                    "Run tests with Vitest",
                    "Install vitest (e.g. `npm install -D vitest`).",
                ),
                "jest" => tool(
                    language,
                    "jest",
                    Vec::new(),
                    Requirement::Required,
                    "Run tests with Jest",
                    "Install jest (e.g. `npm install -D jest`).",
                ),
                "mocha" => tool(
                    language,
                    "mocha",
                    Vec::new(),
                    Requirement::Required,
                    "Run tests with Mocha",
                    "Install mocha (e.g. `npm install -D mocha`).",
                ),
                "node-test" | "node --test" => tool(
                    language,
                    "node-test",
                    vec!["--test".to_string()],
                    Requirement::Required,
                    "Run tests with the Node.js built-in test runner",
                    "Install Node.js 18 or newer.",
                ),
                other => tool(
                    language,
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
                format!("Unknown configured JavaScript test runner '{tester}'"),
                &["auto", "vitest", "jest", "mocha", "node-test"],
                &tester,
            );
        }
        caps.push(cap);

        // Optional dependency audit.
        let audit = select(config, language, "dependency_audit", "auto");
        let pm = detect_package_manager(project, &pkg);
        let (cap, _enabled) = audit_cap(&pkg, language, &audit, pm.as_str());
        caps.push(cap);
    }
    caps
}

#[derive(Debug)]
pub(crate) struct Capability {
    pub(crate) tool: Tool,
    pub(crate) kind: TaskKind,
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) cwd: String,
    pub(crate) unavailable_reason: Option<String>,
}
