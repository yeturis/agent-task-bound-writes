# Agent Task-Bound Writes

Part of [Agent Kit](https://github.com/yeturis/agent-kit), a model-agnostic catalog of independent agent plugins and SDKs.

Task-Bound Writes is a small Rust SDK and CLI for a narrow preflight question: is a proposed MCP write bound to the current user task?

Exact matching is the deterministic default. Semantic matching is optional and must be selected explicitly. The crate is not a general policy engine: it does not authorize a caller, validate tool arguments, or execute a write.

## Choose it when

- A proposed MCP write must match the current task, server, tool, target, action, and intent before dispatch.
- You want exact matching by default and an explicit, fail-closed semantic opt-in only when needed.
- The host already owns authorization and validation. This check is an additional boundary, not a replacement for either.

Start with `cargo run --locked -- check --task examples/task.json --write examples/allow.json`. The matching deny fixture exits with code 2. Pair it with [Agent Delegation](https://github.com/yeturis/agent-delegation) when the exact invocation also needs scoped approval.

## Contract

For a default exact proposal to pass, all of these values must exactly match one manifest entry after JSON decoding:

- task ID
- MCP server
- MCP tool
- target
- action
- intent

Strings are case-sensitive. The exact matcher performs no normalization, prefix matching, wildcarding, or semantic comparison. Unknown JSON fields, invalid manifests, invalid proposals, and missing exact bindings all deny.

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

An offline lexical comparison can be selected explicitly:

```console
cargo run --locked -- check --task examples/task.json --write proposal.json --semantic lexical
```

No semantic classifier or model is called unless a caller chooses one. The existing command without `--semantic` is unchanged.

## SDK

```rust
use task_bound_writes::{Verdict, evaluate};

let decision = evaluate(&task_manifest, &proposed_write);
if decision.verdict == Verdict::Allow {
    // The dispatch layer may proceed to its existing policy checks.
}
```

Do not treat the decision as permission to execute by itself. It checks only task binding.

## Optional semantic matching

`evaluate_semantic` still runs `evaluate` first. An exact match returns immediately without invoking a classifier. If the intent differs, the evaluator calls a `SemanticClassifier` only for bindings whose task ID, server, tool, target, and action match.

The result contains every `SemanticAssessment`, including `confidence` and `ambiguous`. A write is allowed only when exactly one binding reports `equivalent` with confidence at least `MINIMUM_SEMANTIC_CONFIDENCE` and no ambiguity. Unknown, low-confidence, invalid, ambiguous, or failed classifications deny.

```rust
use task_bound_writes::{
    LexicalSemanticClassifier, Verdict, evaluate_semantic,
};

let decision = evaluate_semantic(
    &task_manifest,
    &proposed_write,
    &LexicalSemanticClassifier,
);
if decision.result.verdict == Verdict::Allow {
    // Continue to the existing policy check.
}
```

`LexicalSemanticClassifier` is conservative and offline. It compares normalized token sequences using case folding, punctuation boundaries, a small stop-word list, and narrow inflections and synonyms such as `finish`/`complete` and `renamed`/`rename`. It does not reorder words or guess from partial overlap. The evaluator detects ambiguity when multiple manifest entries qualify.

For a custom local or remote service, implement `SemanticClassifier`. `CommandSemanticClassifier` is an explicit command-backed seam. It sends one JSON object containing `binding` and `proposed` to standard input and expects one `SemanticClassification` as JSON on standard output:

```json
{"relationship":"equivalent","confidence":0.98,"ambiguous":false}
```

The command must exit successfully. A start, I/O, exit-status, JSON, confidence, or ambiguity error denies the write. Task-Bound Writes never configures a command automatically and launches no model by default. An HTTP adapter can implement the same trait without changing the exact API.

## Existing policy integration

`PolicyAdapter` is the integration seam for an existing policy, including AGT. `evaluate_with_policy` runs the exact task-bound check first. `evaluate_semantic_with_policy` provides the same ordering for an explicitly supplied semantic classifier. They call the adapter only for an accepted binding, and an adapter denial or error remains a no-write result.

This ordering makes Task-Bound Writes additive:

1. The agent binds the concrete MCP route, target, action, and intent to the current task.
2. Task-Bound Writes rejects anything outside the accepted binding.
3. The caller invokes the existing policy through `PolicyAdapter`.
4. MCP dispatch occurs only after both checks allow.

Task-Bound Writes has no AGT dependency and does not replace AGT policy semantics. An AGT adapter should map the existing policy's outcome to `Ok(())` or an error. Keep any credentials and policy data inside that adapter.

## Manifest format

`TaskManifest` uses schema version `1`. Its task ID and every binding field must be non-empty.

See `examples/task.json` and `examples/allow.json` for the complete synthetic format. The samples contain no real customer or service identifiers.

## Limits

This kit deliberately does not:

- parse a natural-language user request
- inspect, canonicalize, sign, or hash MCP arguments or payloads
- know which task is current, authenticate the task manifest, or prevent manifest tampering
- provide authorization, tenancy, data-loss, rate, time, or content policy
- provide a universal semantic model or prove that an asserted intent is true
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

Tests use synthetic data and cover exact acceptance, close mismatches, every bound field, malformed input, lexical equivalence, unknown and low-confidence decisions, ambiguity, classifier failures, and policy composition.

## License

MIT. See `LICENSE`.
