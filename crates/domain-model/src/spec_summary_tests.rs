//! How a summary is stored and read back.
use crate::spec_summary::SpecSummary;
use crate::specs::SpecAmendment;
use crate::AmendmentState;
use serde_json::json;

// spec: spec-summaries/summary/old-changes-read [unit]
#[test]
fn a_change_stored_before_summaries_existed_reads_with_its_reason_and_no_summary() {
    let stored = json!({ "id": "a1", "reason": "The scenario misses the retry", "state": "proposed",
        "files": { "specs/billing/refunds.feature": "@spec:billing.refunds\nFeature: Refunds\n" } });
    let amendment: SpecAmendment = serde_json::from_value(stored.clone()).expect("an older change still reads");
    assert_eq!((amendment.reason.as_str(), amendment.state, amendment.files.len(), amendment.summary.as_ref()), ("The scenario misses the retry", AmendmentState::Proposed, 1, None));
    assert_eq!(serde_json::to_value(&amendment).unwrap().get("summary"), None, "reading it again adds nothing to what is kept");
}

#[test]
fn a_summary_is_kept_and_read_back_whole() {
    let summary: SpecSummary = serde_json::from_value(json!({
        "headline": "H", "why": "W", "technical": "T", "language": "es",
        "blocks": [{ "kind": "text", "text": "x" }, { "kind": "table", "columns": ["a", "b"], "rows": [["1", "2"]] }],
    })).unwrap();
    assert_eq!(serde_json::from_value::<SpecSummary>(serde_json::to_value(&summary).unwrap()).unwrap(), summary);
}
