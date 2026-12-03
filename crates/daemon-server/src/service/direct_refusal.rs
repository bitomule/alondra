//! The check a refused direct envelope failed, as data: the log names it, never a device ID, key,
//! signature or content, and the sender learns no more than «unauthorized» from it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnauthorizedCheck {
    UnknownDevice,
    NotApproved,
    WrongIdentity,
    Expired { late_ms: u64 },
    BadEncoding,
    BadSignature,
}

impl UnauthorizedCheck {
    pub(crate) fn of(error: &alondra_e2e::Error, expires_at_ms: u64, now_ms: u64) -> Self {
        use alondra_e2e::Error;
        match error {
            Error::WrongIdentity => Self::WrongIdentity,
            Error::Expired => Self::Expired { late_ms: now_ms.saturating_sub(expires_at_ms) },
            Error::InvalidSignature | Error::InvalidKey | Error::Crypto => Self::BadSignature,
            _ => Self::BadEncoding,
        }
    }

    /// The `check=` field of the log line, with `late_ms` for a late envelope.
    pub(crate) fn log_field(self) -> String {
        let name = match self {
            Self::UnknownDevice => "unknown_device",
            Self::NotApproved => "not_approved",
            Self::WrongIdentity => "wrong_identity",
            Self::Expired { late_ms } => return format!("check=expired late_ms={late_ms}"),
            Self::BadEncoding => "bad_encoding",
            Self::BadSignature => "bad_signature",
        };
        format!("check={name}")
    }
}
