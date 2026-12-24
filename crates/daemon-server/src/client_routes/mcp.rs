// implements: mcp-sign-in/connect-while-opening
//! The routes of the card that tasks waiting for an MCP server wait on, and of a server the MCP
//! servers screen lists: Connect, where the browser came back to, Reconnect and, for the card, Go
//! on without it. They reach the daemon on this Mac or inside the
//! relay's end-to-end envelope, like every write. Where the browser came back to carries a
//! one-time code: it is handed to Claude in memory and never kept, logged or echoed back.
use super::{Client, Reply};
use alondra_engine_ports::mcp::Opened;
use alondra_domain_model::{Actor, Command, CommandEnvelope, DomainError, InteractionId, MCP_GO_ON_WITHOUT, PROTOCOL_VERSION};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Connect,
    Return,
    Reconnect,
    Without,
}

impl Step {
    pub(crate) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "connect" => Self::Connect,
            "return" => Self::Return,
            "reconnect" => Self::Reconnect,
            "without" => Self::Without,
            _ => return None,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Return {
    address: String,
}

/// What Connect answers the apps and the TUI: the page to sign in at, that the server is
/// connected, or that Claude is still opening the sign-in, which they ask again for.
fn connect_reply(opened: Opened) -> Value {
    match opened {
        Opened::Browser { server, url, port } => json!({"server": server, "url": url, "returns_to_claude": port.is_some(), "port": port}),
        Opened::Connected { server } => json!({"server": server, "connected": true}),
        Opened::Opening { server } => json!({"server": server, "opening": true}),
    }
}

fn invalid() -> Reply {
    Reply::error(DomainError::new("invalid_input", "invalid request body"))
}

impl Client {
    pub(super) async fn mcp_sign_in(
        &self,
        user_id: &str,
        card: &str,
        step: Step,
        body: &Value,
        authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
    ) -> anyhow::Result<Reply> {
        let Some(target) = alondra_engine_ports::mcp::Target::of(card) else { return Ok(invalid()) };
        let card = InteractionId::from(card);
        if step == Step::Return {
            let Ok(back) = serde_json::from_value::<Return>(body.clone()) else { return Ok(invalid()) };
            authorize()?;
            return Ok(match self.api.mcp.give_back(self.domain.clone(), &target, back.address).await {
                Ok(()) => Reply::ok(json!({"ok": true})),
                Err(error) => Reply::error(error),
            });
        }
        if serde_json::from_value::<Empty>(body.clone()).is_err() {
            return Ok(invalid());
        }
        authorize()?;
        Ok(match step {
            Step::Connect => match self.api.mcp.connect(&*self.domain, &target).await {
                Ok(opened) => Reply::ok(connect_reply(opened)),
                Err(error) => Reply::error(error),
            },
            Step::Reconnect => match self.api.mcp.reconnect(&*self.domain, &target) {
                Ok(reconnecting) => Reply::ok(json!({"reconnecting": reconnecting})),
                Err(error) => Reply::error(error),
            },
            Step::Without => self.go_on_without(user_id, &card, authorize)?,
            Step::Return => unreachable!("handled above"),
        })
    }

    fn go_on_without(&self, user_id: &str, card: &InteractionId, authorize: &(dyn Fn() -> anyhow::Result<()> + Sync)) -> anyhow::Result<Reply> {
        let state = self.domain.state();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("mcp-without-{card}").into(),
            expected_revision: state.revision,
            command: Command::AnswerQuestion {
                attachments: vec![],
                interaction_id: card.clone(),
                option_id: MCP_GO_ON_WITHOUT.into(),
                inputs: Default::default(),
            },
        };
        let outcome = self.domain.execute(&Actor::User { user_id: user_id.to_owned() }, &envelope, None, || {
            authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())
        });
        match outcome {
            Ok(_) => Ok(Reply::ok(json!({"ok": true}))),
            Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(Reply::error(error)),
            Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: mcp-sign-in/connect-while-opening/still-opening-answer [unit]
    #[test]
    fn connect_tells_the_apps_that_claude_is_still_opening_the_sign_in() {
        assert_eq!(connect_reply(Opened::Opening { server: "linear".into() }), json!({"server": "linear", "opening": true}));
        assert_eq!(connect_reply(Opened::Connected { server: "linear".into() }), json!({"server": "linear", "connected": true}));
        assert_eq!(
            connect_reply(Opened::Browser { server: "linear".into(), url: "https://linear.app/oauth/authorize?state=s1".into(), port: Some(49_200) }),
            json!({"server": "linear", "url": "https://linear.app/oauth/authorize?state=s1", "returns_to_claude": true, "port": 49_200})
        );
    }
}
