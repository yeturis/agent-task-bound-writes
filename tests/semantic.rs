use std::cell::Cell;

use task_bound_writes::{
    CommandSemanticClassifier, DenialReason, LexicalSemanticClassifier, MatchBasis, PolicyAdapter,
    ProposedWrite, SemanticCheckResult, SemanticClassification, SemanticClassifier,
    SemanticDenialReason, SemanticRelationship, TaskManifest, Verdict, WriteBinding, evaluate,
    evaluate_semantic, evaluate_semantic_with_policy,
};

fn task(intent: &str) -> TaskManifest {
    TaskManifest {
        schema_version: 1,
        task_id: "rename-metric".into(),
        allowed_writes: vec![WriteBinding {
            server: "catalog".into(),
            tool: "rename".into(),
            target: "draft/customer-count".into(),
            action: "rename-to/customer-record-count".into(),
            intent: intent.into(),
        }],
    }
}

fn proposal(intent: &str) -> ProposedWrite {
    ProposedWrite {
        task_id: "rename-metric".into(),
        server: "catalog".into(),
        tool: "rename".into(),
        target: "draft/customer-count".into(),
        action: "rename-to/customer-record-count".into(),
        intent: intent.into(),
    }
}

#[test]
fn exact_matching_remains_the_default() {
    let exact = proposal("complete-requested-metric-rename");
    let result = evaluate(&task("complete-requested-metric-rename"), &exact);

    assert_eq!(result.verdict, Verdict::Allow);
    assert!(result.denial.is_none());
}

#[test]
fn lexical_classifier_allows_only_a_high_confidence_normalized_equivalent() {
    let result = evaluate_semantic(
        &task("complete-requested-metric-rename"),
        &proposal("complete the requested metric renaming"),
        &LexicalSemanticClassifier,
    );

    assert!(result.allows_write());
    assert_eq!(
        result.match_basis,
        MatchBasis::Semantic { binding_index: 0 }
    );
    assert_eq!(
        result.assessments[0].classification.relationship,
        SemanticRelationship::Equivalent
    );
    assert!(result.assessments[0].classification.confidence >= 0.90);
}

#[test]
fn lexical_classifier_fails_closed_on_partial_overlap() {
    let result = evaluate_semantic(
        &task("complete-requested-metric-rename"),
        &proposal("complete requested metric deletion"),
        &LexicalSemanticClassifier,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.assessments[0].classification.relationship,
        SemanticRelationship::Unknown
    );
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::NoEquivalentBinding)
    );
}

#[test]
fn lexical_classifier_does_not_reorder_tokens() {
    let result = evaluate_semantic(
        &task("rename metric in draft"),
        &proposal("draft rename metric in"),
        &LexicalSemanticClassifier,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.assessments[0].classification.relationship,
        SemanticRelationship::Unknown
    );
}

#[test]
fn exact_match_does_not_call_the_semantic_classifier() {
    struct MustNotRun<'a>(&'a Cell<usize>);

    impl SemanticClassifier for MustNotRun<'_> {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            self.0.set(self.0.get() + 1);
            Err("classifier should not run")
        }
    }

    let calls = Cell::new(0);
    let write = proposal("complete-requested-metric-rename");
    let result = evaluate_semantic(
        &task("complete-requested-metric-rename"),
        &write,
        &MustNotRun(&calls),
    );

    assert!(result.allows_write());
    assert_eq!(result.match_basis, MatchBasis::Exact { binding_index: 0 });
    assert_eq!(calls.get(), 0);
}

#[test]
fn non_intent_mismatch_does_not_call_the_semantic_classifier() {
    struct MustNotRun<'a>(&'a Cell<usize>);

    impl SemanticClassifier for MustNotRun<'_> {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            self.0.set(self.0.get() + 1);
            Ok(classification(SemanticRelationship::Equivalent, 1.0, false))
        }
    }

    let calls = Cell::new(0);
    let mut write = proposal("different words");
    write.target = "published/customer-count".into();
    let result = evaluate_semantic(&task("original intent"), &write, &MustNotRun(&calls));

    assert!(!result.allows_write());
    assert_eq!(result.result.denial, Some(DenialReason::NoExactBinding));
    assert_eq!(calls.get(), 0);
}

#[test]
fn low_confidence_equivalence_denies() {
    struct LowConfidence;

    impl SemanticClassifier for LowConfidence {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            Ok(classification(
                SemanticRelationship::Equivalent,
                0.89,
                false,
            ))
        }
    }

    let result = evaluate_semantic(
        &task("original intent"),
        &proposal("rephrased intent"),
        &LowConfidence,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::LowConfidence)
    );
}

#[test]
fn ambiguous_classification_denies() {
    struct Ambiguous;

    impl SemanticClassifier for Ambiguous {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            Ok(classification(SemanticRelationship::Equivalent, 0.99, true))
        }
    }

    let result = evaluate_semantic(
        &task("original intent"),
        &proposal("rephrased intent"),
        &Ambiguous,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::Ambiguous)
    );
}

#[test]
fn equivalent_matches_to_multiple_bindings_are_ambiguous() {
    let mut manifest = task("record approved task");
    manifest
        .allowed_writes
        .push(manifest.allowed_writes[0].clone());

    let result = evaluate_semantic(
        &manifest,
        &proposal("record the approved task"),
        &LexicalSemanticClassifier,
    );

    assert!(!result.allows_write());
    assert_eq!(result.assessments.len(), 2);
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::Ambiguous)
    );
}

#[test]
fn invalid_confidence_denies() {
    struct Invalid;

    impl SemanticClassifier for Invalid {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            Ok(classification(
                SemanticRelationship::Equivalent,
                f64::NAN,
                false,
            ))
        }
    }

    let result = evaluate_semantic(
        &task("original intent"),
        &proposal("rephrased intent"),
        &Invalid,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::InvalidClassification)
    );
}

#[test]
fn classifier_failure_is_visible_and_denied() {
    struct Failing;

    impl SemanticClassifier for Failing {
        type Error = &'static str;

        fn classify(
            &self,
            _: &WriteBinding,
            _: &ProposedWrite,
        ) -> Result<SemanticClassification, Self::Error> {
            Err("offline service unavailable")
        }
    }

    let result = evaluate_semantic(
        &task("original intent"),
        &proposal("rephrased intent"),
        &Failing,
    );

    assert!(!result.allows_write());
    assert_eq!(
        result.semantic_denial,
        Some(SemanticDenialReason::ClassifierError {
            message: "offline service unavailable".into()
        })
    );
}

#[test]
fn command_classifier_start_failure_is_denied() {
    let result = evaluate_semantic(
        &task("original intent"),
        &proposal("rephrased intent"),
        &CommandSemanticClassifier::new("task-bound-writes-command-that-does-not-exist"),
    );

    assert!(!result.allows_write());
    assert!(matches!(
        result.semantic_denial,
        Some(SemanticDenialReason::ClassifierError { .. })
    ));
}

#[test]
fn existing_policy_still_runs_only_after_semantic_acceptance() {
    struct Policy<'a>(&'a Cell<usize>);

    impl PolicyAdapter for Policy<'_> {
        type Denial = &'static str;

        fn check(&self, _: &ProposedWrite) -> Result<(), Self::Denial> {
            self.0.set(self.0.get() + 1);
            Err("existing policy denied")
        }
    }

    let calls = Cell::new(0);
    let allowed = task("record approved task");
    let result = evaluate_semantic_with_policy(
        &allowed,
        &proposal("record the approved task"),
        &LexicalSemanticClassifier,
        &Policy(&calls),
    );

    assert!(!result.allows_write());
    assert_eq!(calls.get(), 1);
    assert!(matches!(
        result.result.denial,
        Some(DenialReason::ExternalPolicyDenied { .. })
    ));

    let calls = Cell::new(0);
    let denied: SemanticCheckResult = evaluate_semantic_with_policy(
        &allowed,
        &proposal("delete the approved task"),
        &LexicalSemanticClassifier,
        &Policy(&calls),
    );
    assert!(!denied.allows_write());
    assert_eq!(calls.get(), 0);
}

fn classification(
    relationship: SemanticRelationship,
    confidence: f64,
    ambiguous: bool,
) -> SemanticClassification {
    SemanticClassification {
        relationship,
        confidence,
        ambiguous,
    }
}
