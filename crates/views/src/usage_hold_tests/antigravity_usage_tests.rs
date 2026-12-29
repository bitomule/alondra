use super::*;

// spec: antigravity-usage/usage/used-up-quota-holds-the-group [unit]
// spec: antigravity-usage/usage/used-up-quota-without-a-reset-waits-for-a-reading [unit]
// spec: antigravity-usage/usage/model-no-pool-names [unit]
#[test]
fn a_used_up_antigravity_quota_names_the_group_that_ran_out_when_a_reading_does() {
    assert_eq!(states(&held_group(Some(NOON), true), true), ["Límite de Antigravity (gemini-4) hasta las 12:00", "Antigravity (gemini-4) limit until 12:00"]);
    assert_eq!(states(&held_group(None, true), true),
        ["Límite de Antigravity (gemini-4) · sigue cuando la cuenta tenga margen", "Antigravity (gemini-4) limit · goes on when the account has room"]);
    assert_eq!(states(&held_group(None, false), true),
        ["Límite de Antigravity · sigue cuando la cuenta tenga margen", "Antigravity limit · goes on when the account has room"]);
}
