use super::super::UnauthorizedCheck;
use alondra_e2e::Error;

#[test]
fn each_failed_check_has_its_own_name_in_the_log() {
    let at = |error| UnauthorizedCheck::of(&error, 1_000, 1_250).log_field();
    assert_eq!(at(Error::Expired), "check=expired late_ms=250");
    assert_eq!(at(Error::InvalidSignature), "check=bad_signature");
    assert_eq!(at(Error::WrongIdentity), "check=wrong_identity");
    assert_eq!(at(Error::InvalidEncoding), "check=bad_encoding");
    assert_eq!(UnauthorizedCheck::UnknownDevice.log_field(), "check=unknown_device");
    assert_eq!(UnauthorizedCheck::NotApproved.log_field(), "check=not_approved");
}
