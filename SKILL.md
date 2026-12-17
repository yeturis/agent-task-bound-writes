---
name: task-bound-writes
description: Preflight a proposed MCP write against an exact or explicitly selected semantic user-task binding before dispatch.
---

# Task-Bound Writes

Use this kit when an agent is about to dispatch an MCP write.

1. Identify the current task manifest from trusted task context.
2. Build a `ProposedWrite` with the exact task ID, MCP server, tool, target, action, and asserted intent.
3. Run `task-bound check --task <manifest.json> --write <proposal.json>` or call `evaluate`.
4. If and only if the task-bound result is allow, continue to the existing policy engine.
5. Dispatch only after that policy also allows. On every mismatch, parse error, or policy error, perform no write.

Exact matching is the default and invokes no classifier. A caller may explicitly select the offline lexical classifier with `--semantic lexical` or call `evaluate_semantic` with an approved classifier. Semantic acceptance requires a single high-confidence, non-ambiguous match after the route, target, and action already match. Unknown and low-confidence classifications deny.

Never use wildcards or normalization around an exact denial. Never configure a remote command or model implicitly. This kit checks task binding only; existing authorization and payload checks remain required.
