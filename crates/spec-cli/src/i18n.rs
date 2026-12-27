// implements: spec-cli
use std::cell::Cell;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

static DETECTED: OnceLock<Lang> = OnceLock::new();

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn lang() -> Lang {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| *DETECTED.get_or_init(detected))
}

/// The language this thread speaks from now on, whatever the user's is.
pub fn set_for_this_thread(lang: Lang) {
    OVERRIDE.with(|language| language.set(Some(lang)));
}

fn detected() -> Lang {
    detect(|key| if key == SYSTEM_LANGUAGE { system_language() } else { std::env::var(key).ok() })
}

const SYSTEM_LANGUAGE: &str = "macOS AppleLanguages";

fn system_language() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split(|c: char| c == '"' || c == '(' || c == ',' || c.is_whitespace()).find(|word| !word.is_empty() && *word != ")").map(str::to_owned)
}

/// `ALONDRA_LANG` wins, then the macOS system language, then LC_ALL, LC_MESSAGES and LANG.
fn detect(get: impl Fn(&str) -> Option<String>) -> Lang {
    ["ALONDRA_LANG", SYSTEM_LANGUAGE, "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| get(key).filter(|value| !value.trim().is_empty()))
        .map_or(Lang::En, |value| from_locale(&value))
}

fn from_locale(value: &str) -> Lang {
    let value = value.trim().to_ascii_lowercase();
    let spanish = value == "es" || ["es_", "es-", "es.", "es@"].iter().any(|prefix| value.starts_with(prefix));
    if spanish { Lang::Es } else { Lang::En }
}

/// `tr!("English", "Español")` picks the string for the current language.
macro_rules! tr {
    ($en:literal, $es:literal) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::En => $en,
            $crate::i18n::Lang::Es => $es,
        }
    };
}

/// `trf!("{n} left", "quedan {n}")`: like `tr!` but both are format strings with inline captures.
macro_rules! trf {
    ($en:literal, $es:literal) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::En => format!($en),
            $crate::i18n::Lang::Es => format!($es),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        move |key| pairs.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone())
    }

    #[test]
    fn spanish_locales_pick_spanish_and_everything_else_english() {
        for value in ["es_ES.UTF-8", "es", "es-419", "es@euro"] {
            assert_eq!(detect(env(&[("LANG", value)])), Lang::Es, "{value}");
        }
        for value in ["en_US.UTF-8", "C", "est_EE", "eu_ES.UTF-8"] {
            assert_eq!(detect(env(&[("LANG", value)])), Lang::En, "{value}");
        }
        assert_eq!(detect(env(&[])), Lang::En);
    }

    #[test]
    fn the_override_of_alondra_comes_before_the_posix_variables() {
        assert_eq!(detect(env(&[("ALONDRA_LANG", "en"), ("LC_ALL", "es_ES.UTF-8")])), Lang::En);
        assert_eq!(detect(env(&[("LC_ALL", "es_ES.UTF-8"), ("LANG", "en_US")])), Lang::Es);
    }
}
