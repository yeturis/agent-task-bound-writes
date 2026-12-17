//! Fail-closed binding of proposed MCP writes to a user's current task.
//!
//! Exact matching remains the default and is fully offline. Opt-in semantic
//! matching is available through an explicit classifier. It does not execute
//! writes, inspect arguments, or replace an existing authorization policy.

use serde::{Deserialize, Serialize};

mod semantic;

pub use semantic::{
    CommandClassifierError, CommandSemanticClassifier, LexicalSemanticClassifier,
    MINIMUM_SEMANTIC_CONFIDENCE, MatchBasis, SemanticAssessment, SemanticCheckResult,
    SemanticClassification, SemanticClassifier, SemanticDenialReason, SemanticRelationship,
    evaluate_semantic, evaluate_semantic_with_policy,
};

/// A task manifest containing only the writes explicitly approved for the task.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TaskManifest {
    pub schema_version: u32,
    pub task_id: String,
    pub allowed_writes: Vec<WriteBinding>,
}

/// The exact route and purpose of one allowed MCP write.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WriteBinding {
    pub server: String,
    pub tool: String,
    pub target: String,
    pub action: String,
    pub intent: String,
}

/// A write proposed by an agent, before any MCP call is made.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedWrite {
    pub task_id: String,
    pub server: String,
    pub tool: String,
    pub target: String,
    pub action: String,
    pub intent: String,
}

/// The stable outcome of a task-bound check.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allow,
    Deny,
}

/// A structured reason for a decision.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum DenialReason {
    InvalidManifest,
    InvalidProposal,
    TaskIdMismatch,
    NoExactBinding,
    ExternalPolicyDenied { reason: String },
}

/// The result consumed by an MCP dispatch boundary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckResult {
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denial: Option<DenialReason>,
}

impl CheckResult {
    #[must_use]
    pub const fn allows_write(&self) -> bool {
        matches!(self.verdict, Verdict::Allow)
    }

    fn allow() -> Self {
        Self {
            verdict: Verdict::Allow,
            denial: None,
        }
    }

    fn deny(reason: DenialReason) -> Self {
        Self {
            verdict: Verdict::Deny,
            denial: Some(reason),
        }
    }
}

/// An integration point for an existing policy engine such as AGT.
///
/// The task-bound check runs first. An adapter is called only after the
/// proposed write exactly matches the task manifest.
pub trait PolicyAdapter {
    type Denial;

    fn check(&self, proposed: &ProposedWrite) -> Result<(), Self::Denial>;
}

impl TaskManifest {
    /// Validates structural assumptions used by the exact matcher.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.schema_version == 1
            && !self.task_id.is_empty()
            && !self.allowed_writes.is_empty()
            && self.allowed_writes.iter().all(WriteBinding::is_valid)
    }
}

impl WriteBinding {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        required(&self.server)
            && required(&self.tool)
            && required(&self.target)
            && required(&self.action)
            && required(&self.intent)
    }
}

impl ProposedWrite {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        required(&self.task_id)
            && required(&self.server)
            && required(&self.tool)
            && required(&self.target)
            && required(&self.action)
            && required(&self.intent)
    }
}

fn required(value: &str) -> bool {
    !value.is_empty() && !value.trim().is_empty()
}

/// Checks exact task, route, target, action, and intent equality.
///
/// Matching is byte-for-byte after JSON decoding. There is no normalization,
/// wildcarding, prefix matching, fuzzy intent comparison, or tool execution.
#[must_use]
pub fn evaluate(manifest: &TaskManifest, proposed: &ProposedWrite) -> CheckResult {
    if !manifest.is_valid() {
        return CheckResult::deny(DenialReason::InvalidManifest);
    }
    if !proposed.is_valid() {
        return CheckResult::deny(DenialReason::InvalidProposal);
    }
    if proposed.task_id != manifest.task_id {
        return CheckResult::deny(DenialReason::TaskIdMismatch);
    }

    let exact_match = manifest.allowed_writes.iter().any(|binding| {
        binding.server == proposed.server
            && binding.tool == proposed.tool
            && binding.target == proposed.target
            && binding.action == proposed.action
            && binding.intent == proposed.intent
    });

    if exact_match {
        CheckResult::allow()
    } else {
        CheckResult::deny(DenialReason::NoExactBinding)
    }
}

/// Runs task binding before an optional existing policy.
///
/// A task-bound denial never calls the adapter. Any adapter denial or error
/// keeps the final verdict as deny. Callers must only execute after `allow`.
#[must_use]
pub fn evaluate_with_policy<P>(
    manifest: &TaskManifest,
    proposed: &ProposedWrite,
    policy: &P,
) -> CheckResult
where
    P: PolicyAdapter,
    P::Denial: core::fmt::Display,
{
    let task_result = evaluate(manifest, proposed);
    if !task_result.allows_write() {
        return task_result;
    }

    match policy.check(proposed) {
        Ok(()) => CheckResult::allow(),
        Err(error) => CheckResult::deny(DenialReason::ExternalPolicyDenied {
            reason: error.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> TaskManifest {
        TaskManifest {
            schema_version: 1,
            task_id: "task-42".into(),
            allowed_writes: vec![WriteBinding {
                server: "ado".into(),
                tool: "work_items.update".into(),
                target: "work-item:123".into(),
                action: "set-state:committed".into(),
                intent: "record-approved-task".into(),
            }],
        }
    }

    fn proposed() -> ProposedWrite {
        ProposedWrite {
            task_id: "task-42".into(),
            server: "ado".into(),
            tool: "work_items.update".into(),
            target: "work-item:123".into(),
            action: "set-state:committed".into(),
            intent: "record-approved-task".into(),
        }
    }

    #[test]
    fn allows_only_an_exact_binding() {
        assert_eq!(evaluate(&manifest(), &proposed()).verdict, Verdict::Allow);
    }

    #[test]
    fn every_binding_component_is_exact() {
        let base = proposed();
        let proposals = [
            ProposedWrite {
                task_id: "task-43".into(),
                ..base.clone()
            },
            ProposedWrite {
                server: "Ado".into(),
                ..base.clone()
            },
            ProposedWrite {
                tool: "work_items.update*".into(),
                ..base.clone()
            },
            ProposedWrite {
                target: "work-item:12".into(),
                ..base.clone()
            },
            ProposedWrite {
                action: "set-state:done".into(),
                ..base.clone()
            },
            ProposedWrite {
                intent: "record task".into(),
                ..base
            },
        ];

        for proposal in proposals {
            assert_eq!(evaluate(&manifest(), &proposal).verdict, Verdict::Deny);
        }
    }

    #[test]
    fn malformed_inputs_deny() {
        let mut manifest = manifest();
        manifest.allowed_writes.clear();
        assert_eq!(
            evaluate(&manifest, &proposed()).denial,
            Some(DenialReason::InvalidManifest)
        );

        let mut proposal = proposed();
        proposal.target.clear();
        assert_eq!(
            evaluate(&self::manifest(), &proposal).denial,
            Some(DenialReason::InvalidProposal)
        );
    }

    #[test]
    fn adapter_runs_only_after_task_binding() {
        struct Adapter;

        impl PolicyAdapter for Adapter {
            type Denial = &'static str;

            fn check(&self, _: &ProposedWrite) -> Result<(), Self::Denial> {
                Err("AGT denied")
            }
        }

        let result = evaluate_with_policy(&manifest(), &proposed(), &Adapter);
        assert_eq!(
            result.denial,
            Some(DenialReason::ExternalPolicyDenied {
                reason: "AGT denied".into(),
            })
        );
    }

    #[test]
    fn adapter_is_not_called_for_a_task_mismatch() {
        use std::cell::Cell;

        struct Adapter<'a>(&'a Cell<usize>);

        impl PolicyAdapter for Adapter<'_> {
            type Denial = &'static str;

            fn check(&self, _: &ProposedWrite) -> Result<(), Self::Denial> {
                self.0.set(self.0.get() + 1);
                Ok(())
            }
        }

        let calls = Cell::new(0);
        let mut proposal = proposed();
        proposal.target = "work-item:456".into();
        let result = evaluate_with_policy(&manifest(), &proposal, &Adapter(&calls));

        assert_eq!(result.verdict, Verdict::Deny);
        assert_eq!(calls.get(), 0);
    }
}
