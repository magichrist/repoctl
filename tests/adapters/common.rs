use std::path::{Path, PathBuf};

use repoctl::model::{
    Classification, DetectionEvidence, EvidenceKind, FileCounts, Language, LanguageDetection,
    Package, Project, Requirement, Task, TaskKind, Tool,
};

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/adapters/fixtures")
        .join(name)
}

pub fn package(root: &str, language: Language) -> Package {
    Package {
        root: root.to_string(),
        name: format!("pkg-{root}"),
        language,
        manifest: String::new(),
        lockfile: None,
        package_manager: None,
        toolchain: None,
        source_roots: Vec::new(),
        test_roots: Vec::new(),
        dependencies: Vec::new(),
        workspace: None,
    }
}

pub fn detection(language: Language) -> LanguageDetection {
    LanguageDetection {
        language,
        confidence: 1.0,
        evidence: vec![DetectionEvidence::new(
            EvidenceKind::Extension,
            "src/main",
            None,
        )],
        file_count: 1,
        manifest_paths: Vec::new(),
    }
}

pub fn project(root: PathBuf, languages: &[Language], packages: Vec<Package>) -> Project {
    Project {
        root,
        name: "fixture".to_string(),
        languages: languages.iter().copied().map(detection).collect(),
        packages,
        workspaces: Vec::new(),
        files: Vec::<Classification>::new(),
        counts: FileCounts::default(),
        excluded: Vec::new(),
    }
}

pub fn tool(name: &str, command: &str, requirement: Requirement, install_hint: &str) -> Tool {
    Tool {
        name: name.to_string(),
        command: command.to_string(),
        args: Vec::new(),
        version_args: None,
        requirement,
        language: None,
        purpose: format!("test tool {name}"),
        install_hint: install_hint.to_string(),
    }
}

pub fn argv_task(id: &str, argv: &[&str]) -> Task {
    let command = argv.iter().map(|s| (*s).to_string()).collect();
    Task::new(
        id,
        TaskKind::Custom("argv".to_string()),
        id,
        command,
        None,
        Requirement::Required,
        None,
        None,
    )
}

pub fn find_task<'a>(tasks: &'a [Task], id: &str) -> &'a Task {
    tasks.iter().find(|t| t.id == id).unwrap_or_else(|| {
        panic!(
            "task '{id}' not found in {:?}",
            tasks.iter().map(|t| &t.id).collect::<Vec<_>>()
        )
    })
}

pub fn find_tool<'a>(tools: &'a [Tool], name: &str) -> &'a Tool {
    tools.iter().find(|t| t.name == name).unwrap_or_else(|| {
        panic!(
            "tool '{name}' not found in {:?}",
            tools.iter().map(|t| &t.name).collect::<Vec<_>>()
        )
    })
}

#[cfg(unix)]
pub fn is_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Shell invocation used by cross-platform tests that only rely on exit status
/// or environment expansion.
#[cfg(unix)]
pub fn shell_args(script: &str) -> Vec<String> {
    vec!["/bin/sh".to_string(), "-c".to_string(), script.to_string()]
}

#[cfg(not(unix))]
pub fn shell_args(script: &str) -> Vec<String> {
    vec!["cmd".to_string(), "/c".to_string(), script.to_string()]
}

pub fn shell_task(id: &str, script: &str) -> Task {
    let argv = shell_args(script);
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    argv_task(id, &refs)
}
