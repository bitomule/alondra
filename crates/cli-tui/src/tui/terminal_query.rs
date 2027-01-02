// implements: tui-images
//! What the terminal can draw, asked on the thread that draws, with a deadline and nothing left
//! behind: `Picker::from_query_stdio` keeps a thread reading the input after its timeout, and that
//! thread takes the first key the user presses.

use std::io::Write;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

use ratatui_image::FontSize;
use ratatui_image::picker::cap_parser::{Parser, QueryStdioOptions, Response};
use ratatui_image::picker::{Picker, ProtocolType};

const ANSWER_WAIT: Duration = Duration::from_secs(2);
const DEFAULT_FONT: FontSize = FontSize::new(10, 20);

pub fn picker() -> Picker {
    ask(libc::STDIN_FILENO, ANSWER_WAIT, &mut std::io::stdout())
}

fn ask(input: RawFd, wait: Duration, output: &mut impl Write) -> Picker {
    let query = Parser::query(inside_tmux(), options());
    let answers = match output.write_all(query.as_bytes()).and_then(|()| output.flush()) {
        Ok(()) => answers(input, wait),
        Err(_) => Vec::new(),
    };
    picker_from(&answers)
}

fn inside_tmux() -> bool {
    std::env::var("TERM").is_ok_and(|term| term.starts_with("tmux")) || std::env::var("TERM_PROGRAM").is_ok_and(|program| program == "tmux")
}

fn options() -> QueryStdioOptions {
    let named = |variable| std::env::var(variable).is_ok_and(|value| !value.is_empty());
    let mut options = QueryStdioOptions::default();
    if named("WEZTERM_EXECUTABLE") || named("KONSOLE_VERSION") {
        options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
    }
    options
}

fn answers(input: RawFd, wait: Duration) -> Vec<Response> {
    let deadline = Instant::now() + wait;
    let mut parser = Parser::new();
    let mut found = Vec::new();
    let mut chunk = [0u8; 64];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if !readable(input, left) {
            break;
        }
        let read = unsafe { libc::read(input, chunk.as_mut_ptr().cast(), chunk.len()) };
        let Ok(read) = usize::try_from(read) else { break };
        if read == 0 {
            break;
        }
        for byte in &chunk[..read] {
            let more = parser.push(char::from(*byte));
            if more == [Response::Status] {
                return found;
            }
            found.extend(more);
        }
    }
    found
}

fn readable(input: RawFd, wait: Duration) -> bool {
    let mut watched = libc::pollfd { fd: input, events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(wait.as_millis().max(1)).unwrap_or(libc::c_int::MAX);
    loop {
        match unsafe { libc::poll(&mut watched, 1, millis) } {
            -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => continue,
            ready => return ready > 0,
        }
    }
}

pub(super) fn picker_from(answers: &[Response]) -> Picker {
    let font = answers.iter().find_map(|answer| match answer {
        Response::CellSize(Some((width, height))) => Some(FontSize::new(*width, *height)),
        _ => None,
    });
    let protocol = if answers.contains(&Response::Kitty) {
        Some(ProtocolType::Kitty)
    } else if answers.contains(&Response::Sixel) {
        Some(ProtocolType::Sixel)
    } else {
        None
    };
    let Some(font) = font.or(protocol.map(|_| DEFAULT_FONT)) else { return Picker::halfblocks() };
    #[allow(deprecated)]
    let mut picker = Picker::from_fontsize(font);
    if let Some(protocol) = protocol {
        picker.set_protocol_type(protocol);
    }
    picker
}

#[cfg(test)]
mod tests {
    use std::os::fd::{FromRawFd, OwnedFd, AsRawFd};

    use super::*;

    fn terminal() -> (OwnedFd, OwnedFd) {
        let (mut master, mut slave) = (0, 0);
        let opened = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        assert_eq!(opened, 0);
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let mut modes: libc::termios = unsafe { std::mem::zeroed() };
        unsafe {
            libc::tcgetattr(slave.as_raw_fd(), &mut modes);
            libc::cfmakeraw(&mut modes);
            libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &modes);
        }
        (master, slave)
    }

    fn type_into(master: &OwnedFd, bytes: &[u8]) {
        let written = unsafe { libc::write(master.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
        assert_eq!(usize::try_from(written).unwrap(), bytes.len());
    }

    fn next_byte(slave: &OwnedFd) -> Option<u8> {
        if !readable(slave.as_raw_fd(), Duration::from_secs(5)) {
            return None;
        }
        let mut byte = 0u8;
        let read = unsafe { libc::read(slave.as_raw_fd(), (&mut byte as *mut u8).cast(), 1) };
        (read == 1).then_some(byte)
    }

    #[test]
    fn a_terminal_that_does_not_answer_keeps_the_first_key_for_the_keyboard_reader() {
        let (master, slave) = terminal();
        let picker = ask(slave.as_raw_fd(), Duration::from_millis(50), &mut Vec::new());
        assert_eq!(picker.protocol_type(), ProtocolType::Halfblocks);
        type_into(&master, b"n");
        assert_eq!(next_byte(&slave), Some(b'n'));
    }

    #[test]
    fn a_terminal_that_answers_gives_its_graphics_and_cell_size() {
        let (master, slave) = terminal();
        type_into(&master, b"\x1b_Gi=31;OK\x1b\\\x1b[6;14;7t\x1b[0n");
        let picker = ask(slave.as_raw_fd(), Duration::from_secs(5), &mut Vec::new());
        assert_eq!(picker.protocol_type(), ProtocolType::Kitty);
        assert_eq!((picker.font_size().width, picker.font_size().height), (7, 14));
    }

    #[test]
    fn what_follows_the_answer_is_not_read() {
        let (master, slave) = terminal();
        type_into(&master, b"\x1b[0n");
        ask(slave.as_raw_fd(), Duration::from_secs(5), &mut Vec::new());
        type_into(&master, b"n");
        assert_eq!(next_byte(&slave), Some(b'n'));
    }
}
