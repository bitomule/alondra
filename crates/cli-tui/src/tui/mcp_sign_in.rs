// implements: mcp-sign-in/connect-while-opening
//! Connect on the card of the tasks that wait for an MCP server. On the daemon's Mac the sign-in
//! opens in its browser, which comes back to Claude on the same Mac by itself. Elsewhere the
//! browser opens here and comes back to a page that does not load: the user pastes its address,
//! which goes to the daemon and is never kept here, not even as a draft. A node that rests takes
//! its host back to open the sign-in, which may outlast one reply: the daemon then says Claude is
//! still opening it, and Connect asks again until it has the page.
use std::time::Duration;

use serde_json::{Value, json};

use super::{App, Msg, Target};
use crate::client::Client;

/// What the daemon answered to Connect.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    Browser { url: String, returns_to_claude: bool },
    Connected,
    /// Claude is still opening the sign-in: Connect again gives its page once it is open.
    Opening,
}

/// How many times Connect asks while Claude is still opening the sign-in. The daemon holds each ask
/// up to 12 s for Claude's answer, so together they outlast the two minutes a node that rested
/// may take to open its session again.
const ASKS: usize = 12;
/// The pause between two asks, should the daemon answer at once.
const ASK_AGAIN: Duration = Duration::from_secs(1);

pub fn opened(body: &Value) -> Option<Opened> {
    if body["connected"].as_bool() == Some(true) {
        return Some(Opened::Connected);
    }
    if body["opening"].as_bool() == Some(true) {
        return Some(Opened::Opening);
    }
    let url = body["url"].as_str().filter(|url| ["https://", "http://localhost:", "http://127.0.0.1:"].iter().any(|scheme| url.starts_with(scheme)))?;
    Some(Opened::Browser { url: url.to_owned(), returns_to_claude: body["returns_to_claude"].as_bool() == Some(true) })
}

/// Asks Connect with `post` until the daemon says more than that Claude is still opening the
/// sign-in, `pause` between two asks, at most `asks` times: what it said last.
pub fn connect_until_opened(mut post: impl FnMut() -> Result<Value, String>, mut pause: impl FnMut(), asks: usize) -> Result<Value, String> {
    let mut reply = post();
    for _ in 1..asks {
        if !matches!(&reply, Ok(body) if opened(body) == Some(Opened::Opening)) {
            break;
        }
        pause();
        reply = post();
    }
    reply
}

pub fn path(card: &str, step: &str) -> String {
    format!("/mcp-sign-ins/{}/{step}", crate::routes::urlencode(card))
}

impl App {
    pub(super) fn mcp_connect(&mut self, card: &str, server: &str) {
        let path = path(card, "connect");
        #[cfg(test)]
        self.posted.borrow_mut().push((path.clone(), json!({})));
        self.flash(trf!("Opening the sign-in to {server}…", "Abriendo el inicio de sesión en {server}…"));
        let (card, server) = (card.to_owned(), server.to_owned());
        self.spawn(move |tx, target| {
            let client = Client::for_target(target, Duration::from_secs(45));
            let post = || client.post(&path, &json!({})).map_err(|error| format!("{error:#}"));
            let result = connect_until_opened(post, || std::thread::sleep(ASK_AGAIN), ASKS);
            let _ = tx.send(Msg::McpOpened { card, server, result });
        });
    }

    pub(super) fn mcp_reconnect(&mut self, card: &str) {
        self.op(None, path(card, "reconnect"), json!({}),
            tr!("Its nodes read their sign-in again", "Sus nodos vuelven a leer su sesión").into());
    }

    pub(super) fn mcp_opened(&mut self, card: String, server: String, result: Result<Value, String>) {
        let body = match result {
            Ok(body) => body,
            Err(error) => return self.fail(trf!("Could not open the sign-in to {server}: {error}", "No se pudo abrir el inicio de sesión en {server}: {error}")),
        };
        match opened(&body) {
            None => self.fail(trf!("The daemon did not give a sign-in page for {server}", "El daemon no dio una página para iniciar sesión en {server}")),
            Some(Opened::Connected) => self.flash(trf!("{server} is connected: the waiting tasks go on", "{server} está conectado: las tareas que esperan siguen")),
            Some(Opened::Opening) => self.fail(trf!(
                "Claude did not open the sign-in to {server} in time: press Connect again",
                "Claude no abrió a tiempo el inicio de sesión en {server}: pulsa Conectar otra vez"
            )),
            Some(Opened::Browser { url, returns_to_claude }) => {
                super::open_with_mac(&url);
                if !returns_to_claude {
                    self.flash(trf!(
                        "Connect {server} on claude.ai in the browser, then press Reconnect",
                        "Conecta {server} en claude.ai en el navegador y luego pulsa Reconectar"
                    ));
                } else if self.remote_mac().is_none() {
                    self.flash(trf!(
                        "Sign in to {server} in the browser: the waiting tasks go on by themselves",
                        "Inicia sesión en {server} en el navegador: las tareas que esperan siguen solas"
                    ));
                } else {
                    self.flash(tr!("The sign-in page opened in this computer's browser", "La página para iniciar sesión se abrió en el navegador de este equipo"));
                    self.compose(Target::McpReturn { card, server, url }, "");
                }
            }
        }
    }

    pub(super) fn mcp_give_back(&mut self, card: &str, server: &str, address: String) {
        let ok = trf!("Signed in to {server}: the waiting tasks go on", "Sesión iniciada en {server}: las tareas que esperan siguen");
        self.op(None, path(card, "return"), json!({"address": address}), ok);
    }
}
