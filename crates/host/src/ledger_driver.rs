//! The merge driver a clone registers for the spec ledger, as its git configuration writes it.

/// The program of a registered merge driver, from its configuration line
/// (`<program> spec merge-ledger %O %A %B %P`); the program may be single-quoted.
pub fn program(driver: &str) -> Option<String> {
    let driver = driver.trim();
    if let Some(quoted) = driver.strip_prefix('\'') {
        return quoted.split_once('\'').map(|(program, _)| program.to_owned());
    }
    driver.split_whitespace().next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::program;

    #[test]
    fn the_program_is_the_first_word_or_the_first_quoted_text() {
        assert_eq!(program("/opt/alondra/bin/alondra spec merge-ledger %O %A %B %P").as_deref(), Some("/opt/alondra/bin/alondra"));
        assert_eq!(program("'/opt/alondra tools/alondra' spec merge-ledger %O %A %B %P").as_deref(), Some("/opt/alondra tools/alondra"));
        assert_eq!(program("  "), None);
    }
}
