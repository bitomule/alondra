use super::*;

// spec: push-alerts/grouping/same-card-replaces [unit]
// spec: push-alerts/grouping/own-id-per-card-mac-phone [unit]
#[test]
fn a_cards_collapse_id_is_stable_and_belongs_to_one_daemon_and_phone() {
    let (first, second) = (URL_SAFE_NO_PAD.encode([1u8; 32]), URL_SAFE_NO_PAD.encode([2u8; 32]));
    let daemon = SigningKey::from_slice(&[3u8; 32]).unwrap();
    let restarted = SigningKey::from_slice(&[3u8; 32]).unwrap();
    let other = SigningKey::from_slice(&[4u8; 32]).unwrap();
    let card = "t-push-group-retract-result-1";
    let id = crate::service::collapse_id(&daemon, &first, card);
    assert_eq!(id, crate::service::collapse_id(&restarted, &first, card), "the same card replaces its notification");
    assert_ne!(id, crate::service::collapse_id(&daemon, &first, "t-push-group-retract-result-2"));
    assert_ne!(id, crate::service::collapse_id(&daemon, &second, card), "each phone has its own ids");
    assert_ne!(id, crate::service::collapse_id(&other, &first, card), "the phone and the card alone do not give the id");
    assert!(id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
}
