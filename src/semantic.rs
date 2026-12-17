use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::{
    CheckResult, DenialReason, PolicyAdapter, ProposedWrite, TaskManifest, Verdict, WriteBinding,
    evaluate,
};

/// A semantic match must report at least this much confidence to be accepted.
pub const MINIMUM_SEMANTIC_CONFIDENCE: f64 = 0.90;

/// The relationship a classifier reports for one allowed intent and proposal.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticRelationship {
    Equivalent,
    Different,
    Unknown,
}

/// A classifier's decision for one allowed intent and one proposed intent.
///
/// `confidence` is in the inclusive range `0.0..=1.0` and applies to the
/// selected relationship. An ambiguous or invalid classification never allows
/// a write.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticClassification {
    pub relationship: SemanticRelationship,
    pub confidence: f64,
    pub ambiguous: bool,
}

impl SemanticClassification {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.confidence.is_finite() && (0.0..=1.0).contains(&self.confidence)
    }
}

/// Opt-in semantic classification at the task-binding boundary.
///
/// The evaluator calls a classifier only after task ID, server, tool, target,
/// and action match. Implementations must not perform a write.
pub trait SemanticClassifier {
    type Error;

    fn classify(
        &self,
        binding: &WriteBinding,
        proposed: &ProposedWrite,
    ) -> Result<SemanticClassification, Self::Error>;
}

/// A conservative offline classifier for normalized lexical equivalents.
///
/// It accepts only equal token sequences after case, punctuation, stop-word, and
/// narrowly scoped inflection/synonym normalization. Partial overlap and
/// assertions it cannot prove return `Unknown` or `Different`.
#[derive(Clone, Copy, Debug, Default)]
pub struct LexicalSemanticClassifier;

impl SemanticClassifier for LexicalSemanticClassifier {
    type Error = core::convert::Infallible;

    fn classify(
        &self,
        binding: &WriteBinding,
        proposed: &ProposedWrite,
    ) -> Result<SemanticClassification, Self::Error> {
        let allowed = normalize_intent(&binding.intent);
        let actual = normalize_intent(&proposed.intent);

        if allowed.tokens == actual.tokens && !allowed.tokens.is_empty() {
            let confidence = if allowed.changed || actual.changed {
                0.94
            } else {
                0.98
            };
            return Ok(SemanticClassification {
                relationship: SemanticRelationship::Equivalent,
                confidence,
                ambiguous: false,
            });
        }

        let shared = allowed
            .tokens
            .iter()
            .filter(|token| actual.tokens.contains(token))
            .count();
        let relationship = if shared == 0 {
            SemanticRelationship::Different
        } else {
            SemanticRelationship::Unknown
        };

        Ok(SemanticClassification {
            relationship,
            confidence: if shared == 0 { 0.80 } else { 0.40 },
            ambiguous: false,
        })
    }
}

#[derive(Debug)]
struct NormalizedIntent {
    tokens: Vec<String>,
    changed: bool,
}

fn normalize_intent(intent: &str) -> NormalizedIntent {
    let raw = tokenize(intent);
    let mut tokens = Vec::new();
    let mut changed = false;

    for token in raw {
        if is_stop_word(&token) {
            changed = true;
            continue;
        }

        let normalized = normalize_token(&token);
        changed |= normalized != token;
        tokens.push(normalized);
    }

    NormalizedIntent { tokens, changed }
}

fn tokenize(intent: &str) -> Vec<String> {
    intent
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn is_stop_word(token: &str) -> bool {
    matches!(
        token,
        "a" | "an" | "the" | "to" | "of" | "for" | "on" | "in" | "at" | "with" | "and" | "by"
    )
}

fn normalize_token(token: &str) -> String {
    match token {
        "approved" | "approval" | "approving" => "approve",
        "completed" | "completing" | "completion" | "finish" | "finished" | "finishing" => {
            "complete"
        }
        "created" | "creating" | "creation" => "create",
        "deleted" | "deleting" | "deletion" => "delete",
        "renamed" | "renaming" => "rename",
        "recorded" | "recording" => "record",
        "requested" | "requesting" => "request",
        "updated" | "updating" => "update",
        token => token,
    }
    .to_owned()
}

/// One classifier response, retained to make confidence and ambiguity explicit.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticAssessment {
    pub binding_index: usize,
    pub classification: SemanticClassification,
}

/// How a semantic-capable evaluation accepted a proposal.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MatchBasis {
    Exact {
        binding_index: usize,
    },
    Semantic {
        binding_index: usize,
    },
    #[default]
    None,
}

/// Why semantic matching did not permit a write.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SemanticDenialReason {
    ClassifierError { message: String },
    InvalidClassification,
    LowConfidence,
    Ambiguous,
    NoEquivalentBinding,
}

/// A decision plus the evidence returned by an optional semantic classifier.
///
/// Its flattened JSON retains the existing `verdict` and `denial` shape.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticCheckResult {
    #[serde(flatten)]
    pub result: CheckResult,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub assessments: Vec<SemanticAssessment>,
    #[serde(default)]
    pub match_basis: MatchBasis,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_denial: Option<SemanticDenialReason>,
}

impl SemanticCheckResult {
    #[must_use]
    pub const fn allows_write(&self) -> bool {
        self.result.allows_write()
    }
}

/// Uses exact matching first, then optionally classifies intent for bindings
/// whose task, route, target, and action already match.
///
/// No classifier is called for malformed input, mismatched tasks, or an exact
/// binding. Unknown, low-confidence, invalid, ambiguous, or failed
/// classifications deny.
#[must_use]
pub fn evaluate_semantic<C>(
    manifest: &TaskManifest,
    proposed: &ProposedWrite,
    classifier: &C,
) -> SemanticCheckResult
where
    C: SemanticClassifier,
    C::Error: core::fmt::Display,
{
    let exact = evaluate(manifest, proposed);
    if exact.allows_write() {
        let binding_index = manifest
            .allowed_writes
            .iter()
            .position(|binding| exact_binding(binding, proposed))
            .expect("an allowed exact check must have an exact binding");
        return SemanticCheckResult {
            result: exact,
            assessments: Vec::new(),
            match_basis: MatchBasis::Exact { binding_index },
            semantic_denial: None,
        };
    }

    if !matches!(exact.denial, Some(DenialReason::NoExactBinding)) {
        return SemanticCheckResult {
            result: exact,
            assessments: Vec::new(),
            match_basis: MatchBasis::None,
            semantic_denial: None,
        };
    }

    let candidates: Vec<(usize, &WriteBinding)> = manifest
        .allowed_writes
        .iter()
        .enumerate()
        .filter(|(_, binding)| same_non_intent_fields(binding, proposed))
        .collect();

    if candidates.is_empty() {
        return semantic_failure(exact, Vec::new(), SemanticDenialReason::NoEquivalentBinding);
    }

    let mut assessments = Vec::with_capacity(candidates.len());
    let mut equivalent = Vec::new();
    let mut saw_low_confidence = false;

    for (binding_index, binding) in candidates {
        let classification = match classifier.classify(binding, proposed) {
            Ok(classification) => classification,
            Err(error) => {
                return semantic_failure(
                    exact,
                    assessments,
                    SemanticDenialReason::ClassifierError {
                        message: error.to_string(),
                    },
                );
            }
        };

        if !classification.is_valid() {
            return semantic_failure(
                exact,
                assessments,
                SemanticDenialReason::InvalidClassification,
            );
        }
        if classification.ambiguous {
            assessments.push(SemanticAssessment {
                binding_index,
                classification,
            });
            return semantic_failure(exact, assessments, SemanticDenialReason::Ambiguous);
        }

        if classification.relationship == SemanticRelationship::Equivalent {
            if classification.confidence < MINIMUM_SEMANTIC_CONFIDENCE {
                saw_low_confidence = true;
            } else {
                equivalent.push(binding_index);
            }
        }
        assessments.push(SemanticAssessment {
            binding_index,
            classification,
        });
    }

    if equivalent.len() > 1 {
        return semantic_failure(exact, assessments, SemanticDenialReason::Ambiguous);
    }
    if let Some(binding_index) = equivalent.first() {
        return SemanticCheckResult {
            result: CheckResult::allow(),
            assessments,
            match_basis: MatchBasis::Semantic {
                binding_index: *binding_index,
            },
            semantic_denial: None,
        };
    }

    semantic_failure(
        exact,
        assessments,
        if saw_low_confidence {
            SemanticDenialReason::LowConfidence
        } else {
            SemanticDenialReason::NoEquivalentBinding
        },
    )
}

fn exact_binding(binding: &WriteBinding, proposed: &ProposedWrite) -> bool {
    same_non_intent_fields(binding, proposed) && binding.intent == proposed.intent
}

fn same_non_intent_fields(binding: &WriteBinding, proposed: &ProposedWrite) -> bool {
    binding.server == proposed.server
        && binding.tool == proposed.tool
        && binding.target == proposed.target
        && binding.action == proposed.action
}

fn semantic_failure(
    mut result: CheckResult,
    assessments: Vec<SemanticAssessment>,
    reason: SemanticDenialReason,
) -> SemanticCheckResult {
    result.verdict = Verdict::Deny;
    result.denial.get_or_insert(DenialReason::NoExactBinding);
    SemanticCheckResult {
        result,
        assessments,
        match_basis: MatchBasis::None,
        semantic_denial: Some(reason),
    }
}

/// Runs semantic task binding before an optional existing policy.
#[must_use]
pub fn evaluate_semantic_with_policy<C, P>(
    manifest: &TaskManifest,
    proposed: &ProposedWrite,
    classifier: &C,
    policy: &P,
) -> SemanticCheckResult
where
    C: SemanticClassifier,
    C::Error: core::fmt::Display,
    P: PolicyAdapter,
    P::Denial: core::fmt::Display,
{
    let mut task_result = evaluate_semantic(manifest, proposed, classifier);
    if !task_result.allows_write() {
        return task_result;
    }

    if let Err(error) = policy.check(proposed) {
        task_result.result = CheckResult::deny(DenialReason::ExternalPolicyDenied {
            reason: error.to_string(),
        });
    }
    task_result
}

/// A command-backed classifier seam for explicitly configured model services.
///
/// The command receives one JSON request on standard input:
/// `{"binding": {...}, "proposed": {...}}`. It must return a
/// [`SemanticClassification`] as JSON on standard output and exit successfully.
/// No command is configured or invoked by the default exact API.
#[derive(Clone, Debug)]
pub struct CommandSemanticClassifier {
    program: OsString,
    args: Vec<OsString>,
}

impl CommandSemanticClassifier {
    #[must_use]
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
        }
    }

    #[must_use]
    pub fn arg(mut self, argument: impl Into<OsString>) -> Self {
        self.args.push(argument.into());
        self
    }

    #[must_use]
    pub fn args<I, S>(mut self, arguments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(arguments.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn program(&self) -> &OsStr {
        &self.program
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandClassifierError(String);

impl core::fmt::Display for CommandClassifierError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl core::error::Error for CommandClassifierError {}

#[derive(Serialize)]
struct CommandClassifierRequest<'a> {
    binding: &'a WriteBinding,
    proposed: &'a ProposedWrite,
}

impl SemanticClassifier for CommandSemanticClassifier {
    type Error = CommandClassifierError;

    fn classify(
        &self,
        binding: &WriteBinding,
        proposed: &ProposedWrite,
    ) -> Result<SemanticClassification, Self::Error> {
        let request = serde_json::to_vec(&CommandClassifierRequest { binding, proposed }).map_err(
            |error| CommandClassifierError(format!("could not encode request: {error}")),
        )?;

        let mut child = Command::new(&self.program)
            .args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                CommandClassifierError(format!("could not start classifier: {error}"))
            })?;

        child
            .stdin
            .take()
            .ok_or_else(|| CommandClassifierError("classifier stdin was unavailable".into()))?
            .write_all(&request)
            .map_err(|error| CommandClassifierError(format!("could not send request: {error}")))?;

        let output = child.wait_with_output().map_err(|error| {
            CommandClassifierError(format!("could not wait for classifier: {error}"))
        })?;
        if !output.status.success() {
            return Err(CommandClassifierError(format!(
                "classifier exited with {}; stderr: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        serde_json::from_slice(&output.stdout).map_err(|error| {
            CommandClassifierError(format!("invalid classifier response: {error}"))
        })
    }
}
