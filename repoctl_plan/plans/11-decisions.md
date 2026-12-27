# Architectural Decisions

1. **Rust implementation:** one portable CLI binary, strong types, process/filesystem support.
2. **Four managed languages:** Python, JavaScript, TypeScript, Rust only receive first-class adapters in v1.
3. **Three core config files:** `.repoctl/config.yaml`, `.repoctl/policies.yaml`, `.repoctl/baseline.json`; optional `workflows/default.yaml`.
4. **Small flat CLI:** `init`, `detect`, `inspect`, `doctor`, `test`, `check`, `build`, `verify`, `commit-gate`, `kaizen`, `agent`, `release`.
5. **Orchestrate existing tools:** do not reimplement formatters, compilers, test runners, or security scanners.
6. **Kaizen is first-class:** its own rule registry, baseline, ratchet, and reports.
7. **Provider-neutral agent support:** AGENTS.md plus text/JSON context; no vendor lock-in.
8. **Full verification remains authoritative:** incremental checks never replace full main/release validation.
9. **No automatic commit or baseline mutation:** consequential Git/policy actions stay explicit and reviewable.
