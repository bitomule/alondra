//! The one state of this terminal's link to its Mac. Loads, notices, the tab title and the retry of
//! what did not arrive all read it: nothing else says whether the Mac answers.

/// How long the Mac must go without answering before the user is told.
pub const NOTICE_AFTER_MS: i64 = 30_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    /// Nothing has answered yet.
    #[default]
    Connecting,
    Online,
    /// The Mac stopped answering at `since`.
    Unreachable { since: i64 },
}

impl Connection {
    /// The Mac answered. True when it had not been answering: what waits for it is sent again.
    pub fn reached(&mut self) -> bool {
        let came_back = !matches!(self, Connection::Online);
        *self = Connection::Online;
        came_back
    }

    /// The Mac did not answer. A link already unreachable keeps the moment it was lost.
    pub fn lost(&mut self, now: i64) {
        if !matches!(self, Connection::Unreachable { .. }) {
            *self = Connection::Unreachable { since: now };
        }
    }

    pub fn is_online(self) -> bool {
        self == Connection::Online
    }

    pub fn is_unreachable(self) -> bool {
        matches!(self, Connection::Unreachable { .. })
    }

    /// Whether the user is told the Mac does not answer: only after `NOTICE_AFTER_MS`.
    pub fn notice_due(self, now: i64) -> bool {
        matches!(self, Connection::Unreachable { since } if now - since >= NOTICE_AFTER_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_waits_thirty_seconds_from_the_first_loss() {
        let mut connection = Connection::Online;
        connection.lost(1_000);
        connection.lost(20_000);
        assert!(connection.is_unreachable());
        assert!(!connection.notice_due(30_999));
        assert!(connection.notice_due(31_000));
    }

    #[test]
    fn reaching_the_mac_again_reports_the_return_once() {
        let mut connection = Connection::default();
        assert!(connection.reached(), "the first answer is a return for what waited");
        assert!(!connection.reached());
        connection.lost(5);
        assert!(connection.reached());
        assert!(!connection.notice_due(1_000_000));
    }

    #[test]
    fn connecting_never_shows_the_notice() {
        assert!(!Connection::Connecting.notice_due(i64::MAX));
    }
}
