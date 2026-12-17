use task_bound_writes::{
    DenialReason, ProposedWrite, TaskManifest, Verdict, WriteBinding, evaluate,
};

fn task() -> TaskManifest {
    TaskManifest {
        schema_version: 1,
        task_id: "rename-customer-metric".into(),
        allowed_writes: vec![WriteBinding {
            server: "synthetic-data-catalog".into(),
            tool: "rename".into(),
            target: "catalog/drafts/customer-count".into(),
            action: "rename-to/customer-record-count".into(),
            intent: "complete-requested-metric-rename".into(),
        }],
    }
}

fn exact_write() -> ProposedWrite {
    ProposedWrite {
        task_id: "rename-customer-metric".into(),
        server: "synthetic-data-catalog".into(),
        tool: "rename".into(),
        target: "catalog/drafts/customer-count".into(),
        action: "rename-to/customer-record-count".into(),
        intent: "complete-requested-metric-rename".into(),
    }
}

#[test]
fn synthetic_exact_write_is_allowed() {
    assert_eq!(evaluate(&task(), &exact_write()).verdict, Verdict::Allow);
}

#[test]
fn synthetic_close_but_different_target_is_denied() {
    let mut write = exact_write();
    write.target = "catalog/published/customer-count".into();

    let result = evaluate(&task(), &write);
    assert_eq!(result.verdict, Verdict::Deny);
    assert_eq!(result.denial, Some(DenialReason::NoExactBinding));
}

#[test]
fn synthetic_same_target_for_another_intent_is_denied() {
    let mut write = exact_write();
    write.intent = "test-the-rename-operation".into();

    assert_eq!(evaluate(&task(), &write).verdict, Verdict::Deny);
}
