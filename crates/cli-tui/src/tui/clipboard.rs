// implements: tui-copy
//! The user's clipboard from the terminal: OSC 52 reaches it through ssh, `tmux load-buffer -w`
//! hands it to the terminal outside tmux (which ignores OSC 52 from the programs inside it), and
//! `pbcopy` covers a terminal that ignores OSC 52 when the TUI runs on the user's own Mac.

use std::io::Write;

use base64::Engine;

#[cfg(test)]
thread_local! {
    pub static COPIED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Terminals refuse a longer OSC 52 payload, so a longer text goes through `pbcopy` only.
const OSC52_MAX_BYTES: usize = 100_000;

/// The escape sequence that asks the terminal to put `text` on the system clipboard.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64::engine::general_purpose::STANDARD.encode(text))
}

fn on_own_mac() -> bool {
    cfg!(target_os = "macos") && std::env::var_os("SSH_CONNECTION").is_none() && std::env::var_os("SSH_TTY").is_none()
}

/// Whether the text reached at least one clipboard path.
pub fn copy(text: &str) -> bool {
    #[cfg(test)]
    COPIED.with(|copied| copied.borrow_mut().push(text.to_owned()));
    if cfg!(test) {
        return true;
    }
    if std::env::var("ALONDRA_SANDBOX").as_deref() == Ok("1") {
        return std::env::var_os("ALONDRA_SANDBOX_COPIED").is_some_and(|file| std::fs::write(file, text).is_ok());
    }
    let terminal = if std::env::var_os("TMUX").is_some() {
        pipe("tmux", &["load-buffer", "-w", "-"], text)
    } else {
        text.len() <= OSC52_MAX_BYTES && {
            let mut out = std::io::stdout();
            out.write_all(osc52(text).as_bytes()).is_ok() && out.flush().is_ok()
        }
    };
    let pasteboard = on_own_mac() && pipe("/usr/bin/pbcopy", &[], text);
    terminal || pasteboard
}

fn pipe(program: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc52_carries_the_text_in_base64() {
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
    }
}
