# Repository Invariants

Executable invariants checked by `repoctl` (see `plans/06-kaizen.md` and
`plans/05-configuration.md`). Each has a stable rule ID and is enforced by the
policy engine during `check`, `verify`, and `commit-gate`.

- `[INV-001] forbid shell execution`: `Command::new("sh")` is prohibited in
  `src/**`. Use `std::process::Command` with argument arrays directly.
- `[INV-002] forbid shell execution`: `Command::new("bash")` is prohibited in
  `src/**`. Use `std::process::Command` with argument arrays directly.
- `[INV-003] require manifest`: `Cargo.toml` must exist at the repository root.
- `[INV-004] require agent instructions`: `AGENTS.md` must exist at the
  repository root.

Exceptions to an invariant require a scoped entry in `.repoctl/policies.yaml`
with rule ID, path, reason, owner, and optional expiry.
