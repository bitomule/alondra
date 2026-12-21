// implements: tui-quit
//! The way out of the terminal app. q does what Esc does wherever something is on top of the Inbox
//! or Tasks, and quits only from those two lists; `:q` presses it. Ctrl-c, `:quit` and `:qa` quit
//! from anywhere.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::bindings::{Act, Binding, Shown, Table, same};

pub(super) fn key() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)
}

/// Where q is not a letter and means what Esc means, for the keys read outside the table.
pub(super) fn as_esc(pressed: KeyEvent) -> KeyEvent {
    match same(&pressed, &key()) {
        true => KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        false => pressed,
    }
}

/// Gives q its place in a screen's table: beside Esc, whatever Esc closes there, and the way out
/// when nothing is on top. Every screen takes this one rule, so a new one needs no q of its own.
pub(super) fn bind(table: &mut Table) {
    if table.find(&key()).is_some() {
        return;
    }
    match table.0.iter_mut().find(|binding| binding.keys.iter().any(|taken| taken.code == KeyCode::Esc)) {
        Some(back) => {
            back.keys.push(key());
            back.hint = format!("{}/q", back.hint);
        }
        None => {
            let at = table.0.iter().position(|binding| matches!(binding.act, Act::Usage)).unwrap_or(table.0.len());
            table.0.insert(at, Binding {
                keys: vec![key()], hint: "q".into(), label: tr!("quit", "salir").into(), shown: Shown::Bar, act: Act::Quit,
            });
        }
    }
}
