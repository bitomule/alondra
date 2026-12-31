// implements: phone-push
//! What became of each Live Activity report, as the relay tells it and the Mac's log keeps it.
use super::Flags;
use alondra_domain_model::ActivityCounts;
use serde::Deserialize;

/// What the relay says became of a report it accepted. A relay from before this answer says
/// nothing, and the report counts as accepted all the same.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Fate {
    state: Word,
    #[serde(default)]
    token: Option<Word>,
    #[serde(default)]
    last_push: Option<LastPush>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct LastPush {
    push: Word,
    result: Word,
    seconds_ago: u64,
}

/// A short word that cannot forge a line of the log, nor carry a token into it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
struct Word(String);

impl TryFrom<String> for Word {
    type Error = &'static str;

    fn try_from(word: String) -> Result<Self, Self::Error> {
        let plain = (1..=32).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        plain.then_some(Word(word)).ok_or("not a short word")
    }
}

impl Fate {
    pub(crate) fn read(body: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Answer {
            live_activity: Fate,
        }
        serde_json::from_slice::<Answer>(body).ok().map(|answer| answer.live_activity)
    }
}

impl std::fmt::Display for Fate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}, update token {}", self.state.0, self.token.as_ref().map_or("none", |token| &token.0))?;
        match &self.last_push {
            Some(last) => write!(f, ", last push {} {} {} s ago", last.push.0, last.result.0, last.seconds_ago),
            None => write!(f, ", no push answered yet"),
        }
    }
}

pub(crate) fn sent_line(phone: &str, counts: ActivityCounts, flags: Flags, fate: Option<&Fate>) -> String {
    let ActivityCounts { inbox, needs_you, working, queued } = counts;
    let Flags { active, may_start, urgent } = flags;
    let fate = fate.map_or_else(|| "the relay did not tell what became of it".into(), Fate::to_string);
    format!(
        "Live Activity counts sent to {phone}: inbox {inbox}, waiting {needs_you}, working {working}, queued {queued}; \
         active {active}, may start {may_start}, urgent {urgent}; {fate}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity_push::{Sent, sent};

    const FLAGS: Flags = Flags { active: true, may_start: false, urgent: true };

    // spec: phone-push/live-activity-sends/every-send-is-logged
    #[test]
    fn a_send_is_one_line_with_what_became_of_it() {
        let counts = ActivityCounts { inbox: 3, needs_you: 1, working: 2, queued: 4 };
        let answer = br#"{"live_activity":{"state":"waiting","token":"1a2b3c4d","last_push":{"push":"update","result":"dead_token","seconds_ago":30}}}"#;
        assert_eq!(
            sent_line("phone-1", counts, FLAGS, Fate::read(answer).as_ref()),
            "Live Activity counts sent to phone-1: inbox 3, waiting 1, working 2, queued 4; \
             active true, may start false, urgent true; waiting, update token 1a2b3c4d, last push update dead_token 30 s ago"
        );
        let held = Fate::read(br#"{"live_activity":{"state":"held"}}"#).unwrap();
        assert_eq!(held.to_string(), "held, update token none, no push answered yet");
    }

    // spec: phone-push/live-activity-sends/older-relay-still-accepted
    #[test]
    fn an_answer_that_tells_nothing_is_still_accepted() {
        let token = "ab".repeat(80);
        let whole_token = format!(r#"{{"live_activity":{{"state":"sent","token":"{token}"}}}}"#);
        for body in ["", "<html>", "{}", r#"{"live_activity":{"state":"forged\nline"}}"#, whole_token.as_str()] {
            assert_eq!(Fate::read(body.as_bytes()), None, "{body}");
        }
        assert_eq!(sent(reqwest::StatusCode::ACCEPTED, ""), Sent::Accepted);
        assert!(sent_line("phone-1", ActivityCounts { inbox: 1, ..ActivityCounts::default() }, FLAGS, None).ends_with("; the relay did not tell what became of it"));
    }
}
