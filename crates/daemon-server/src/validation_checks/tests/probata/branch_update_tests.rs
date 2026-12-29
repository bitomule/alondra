use super::*;

// spec: branch-update/presented-pr/presenting-again-is-delivered [unit]
#[test]
fn the_updated_head_is_delivered_once_the_judgment_asked_for_is_recorded() {
    assert_eq!(presented_at_the_updated_head(all_valid()), Ok(()));
}

// spec: branch-update/presented-pr/recorded-judgment-with-more-listed-refused [unit]
#[test]
fn the_updated_head_is_refused_naming_only_what_is_left_after_the_judgment_asked_for() {
    let refused = presented_at_the_updated_head(of(vec![left(ProbataState::Unmet), review(ProbataState::Valid)]));

    assert!(!refused.as_ref().unwrap_err().message.contains(REVIEW), "{refused:?}");
    assert_refused(refused, "validation_pending", &[LEFT]);
}

// spec: branch-update/presented-pr/expired-are-listed [unit]
#[test]
fn a_judgment_that_expired_in_the_update_and_was_not_recorded_again_is_named() {
    let refused = presented_at_the_updated_head(of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]));

    assert!(!refused.as_ref().unwrap_err().message.contains(LEFT), "{refused:?}");
    assert_refused(refused, "validation_pending", &[REVIEW]);
}
