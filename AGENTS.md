# Agent instructions

Before dispatching any MCP write, represent it as a `ProposedWrite` and evaluate it against the trusted current `TaskManifest`.

- Dispatch only on an exact `allow`.
- Treat malformed input, task or binding mismatch, and policy errors as `deny`.
- Run existing authorization after the task-bound check; do not replace it.
- Do not call MCP from the checker itself.
- Keep task manifests explicit. Do not add wildcard or intent-inference behavior.

Run `cargo fmt --all -- --check`, `cargo test --locked --all-targets`, and `cargo clippy --locked --all-targets --all-features -- -D warnings` after code changes.
