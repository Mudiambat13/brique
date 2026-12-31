# Contributing

1. Keep each crate's responsibility narrow; the dependency graph must stay
   acyclic (the AST must not depend on the VM, the lexer not on the driver).
2. Every change needs tests: unit tests next to the code, and a fixture under
   `tests/` for user-visible behavior.
3. Before opening a PR:
   ```sh
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
4. Never disable or weaken a failing test to get CI green.
5. Do not mark a feature as implemented in the README or CHANGELOG until its
   tests pass.
6. `unsafe` is forbidden workspace-wide (`[workspace.lints.rust]`). Any future
   exception must be isolated, documented and tested.
7. Use conventional commits: `feat(lexer): ...`, `fix(types): ...`,
   `test(compiler): ...`, `docs(spec): ...`.

## Releasing

1. Set the version in `Cargo.toml` and `editors/vscode/package.json`, and give the
   changelog a part `## [X.Y.Z] - DATE`.
2. Once CI is green on `main`, push the tag `vX.Y.Z`, or create the release
   with that new tag on the Releases page. `release.yml` builds and tries
   the programs on each system, tries the installers, and then publishes.
