# Agent Task-Bound Writes

Task-Bound Writes is a small Rust SDK and CLI for a narrow preflight question: does a proposed MCP write exactly match a write explicitly bound to the current user task?

It is not a general policy engine. It does not infer whether an intent is reasonable, authorize a caller, validate tool arguments, or execute a write.

## Contract

For a proposal to pass, all of these values must exactly match one manifest entry after JSON decoding:

- task ID
- MCP server
- MCP tool
- target
- action
- intent

Strings are case-sensitive. The matcher performs no normalization, prefix matching, wildcarding, or semantic comparison. Unknown JSON fields, invalid manifests, invalid proposals, and missing exact bindings all deny.

The CLI is read-only. It returns:

- `0` for allow
- `2` for deny
- `64` for invalid arguments or input

## Build and run

```console
cargo build --locked
cargo run --locked -- check --task examples/task.json --write examples/allow.json
cargo run --locked -- check --task examples/task.json --write examples/deny.json
```

The first check prints `{"verdict":"allow"}`. The second prints a denial and exits with code 2. Dispatch code must call the SDK or CLI before every proposed MCP write and must skip dispatch unless the verdict is `allow`.

## SDK

```rust
use task_bound_writes::{Verdict, evaluate};

let decision = evaluate(&task_manifest, &proposed_write);
if decision.verdict == Verdict::Allow {
    // The dispatch layer may proceed to its existing policy checks.
}
```

Do not treat the decision as permission to execute by itself. It checks only task binding.

## Existing policy integration

`PolicyAdapter` is the integration seam for an existing policy, including AGT. `evaluate_with_policy` runs the task-bound check first. It calls the adapter only for an exact match, and an adapter denial or error remains a no-write result.

This ordering makes Task-Bound Writes additive:

1. The agent binds the concrete MCP route, target, action, and intent to the current task.
2. Task-Bound Writes rejects anything outside that exact binding.
3. The caller invokes the existing policy through `PolicyAdapter`.
4. MCP dispatch occurs only after both checks allow.

Task-Bound Writes has no AGT dependency and does not replace AGT policy semantics. An AGT adapter should map the existing policy's outcome to `Ok(())` or an error. Keep any credentials and policy data inside that adapter.

## Manifest format

`TaskManifest` uses schema version `1`. Its task ID and every binding field must be non-empty.

See `examples/task.json` and `examples/allow.json` for the complete synthetic format. The samples contain no real customer or service identifiers.

## Limits

This kit deliberately does not:

- parse a natural-language user request or prove that an asserted intent is true
- inspect, canonicalize, sign, or hash MCP arguments or payloads
- know which task is current, authenticate the task manifest, or prevent manifest tampering
- provide authorization, tenancy, data-loss, rate, time, or content policy
- execute a tool, compensate a failed write, or guarantee eventual delivery
- cache decisions or learn from prior calls

The caller must create manifests from a trusted task context, protect them in transit and at rest, validate the full MCP payload under its own policy, and make the final no-write decision fail closed.

## Agent discovery

`SKILL.md` defines the repository's agent workflow. `AGENTS.md` gives the minimum dispatch rule for agents working in this kit. Agents should use the CLI or SDK before dispatch, never around an already-completed write.

## Development

```console
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets --all-features -- -D warnings
```

Tests use synthetic data and cover exact acceptance, close mismatches, every bound field, malformed input, and policy composition.

## License

MIT. See `LICENSE`.
