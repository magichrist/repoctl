# Repoctl — Rust CLI Project Plan

Repoctl is a Rust CLI for repository engineering across **Python, JavaScript, TypeScript, and Rust**. It detects project structure and orchestrates existing tools, policies, quality ratchets, agent workflows, Git gates, and release checks.

## Principles
- Repoctl itself is written in Rust; managed projects may use any combination of the four supported languages.
- Prefer existing language tools; Repoctl orchestrates rather than replaces them.
- Keep the public CLI small and flat.
- Keep project configuration under `.repoctl/` with three core files and one optional workflow file.
- Treat invariants as executable policy, not documentation alone.
- Incremental checks are optimizations; full verification remains authoritative.
- Never silently skip missing required tools, weaken policy, or mutate the baseline.

## Plan documents
1. `plans/01-scope.md` — vision, scope, non-goals
2. `plans/02-architecture.md` — Rust architecture and internal models
3. `plans/03-cli.md` — commands and semantics
4. `plans/04-detection-adapters.md` — language detection and tool adapters
5. `plans/05-configuration.md` — `.repoctl/` configuration
6. `plans/06-kaizen.md` — quality rules and ratchets
7. `plans/07-agent-readiness.md` — coding-agent interface
8. `plans/08-workflows.md` — development and quality gates
9. `plans/09-testing-ci.md` — tests, CI, safety
10. `plans/10-roadmap.md` — implementation phases
11. `plans/11-decisions.md` — architectural decisions

Examples are in `examples/`.
