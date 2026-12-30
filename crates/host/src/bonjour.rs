//! Bonjour through macOS's own DNS-SD service (mDNSResponder, `dns_sd.h` in libSystem): the daemon
//! advertises its direct listener, terminals find Macs. mDNSResponder calls back more than once
//! (a rename after a name clash, a network change), so every callback only records what it got
//! and never panics: a panic there would abort the whole process.
#[cfg_attr(target_os = "macos", path = "bonjour/macos.rs")]
#[cfg_attr(not(target_os = "macos"), path = "bonjour/unsupported.rs")]
mod platform;

pub use platform::{Advertisement, advertise, browse};

pub const POLICY_DENIED: i32 = -65570;

/// A TXT record: length-prefixed `key=value` strings, each at most 255 bytes.
pub fn txt_record(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut record = Vec::new();
    for (key, value) in pairs {
        let mut entry = format!("{key}={value}").into_bytes();
        entry.truncate(255);
        record.push(entry.len() as u8);
        record.extend(entry);
    }
    record
}

/// A service Bonjour found and resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub host: String,
    pub port: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use std::time::Duration;

    #[test]
    fn txt_entries_are_length_prefixed() {
        assert_eq!(txt_record(&[("mac_id", "mac-1"), ("name", "Ana")]), b"\x0cmac_id=mac-1\x08name=Ana".to_vec());
        let long = "x".repeat(300);
        assert_eq!(txt_record(&[("k", &long)])[0], 255);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "advertises on this Mac's mDNSResponder; run with --ignored"]
    fn an_advertisement_survives_a_second_registration_of_its_name_and_is_found() {
        let regtype = "_alondra-sandbox._tcp";
        let txt = txt_record(&[("mac_id", "mac-test")]);
        let first = advertise("Alondra bonjour test", regtype, 47_901, &txt).unwrap();
        let second = advertise("Alondra bonjour test", regtype, 47_902, &txt).unwrap();
        let found = browse(regtype, Duration::from_secs(4)).unwrap();
        assert!(found.iter().any(|f| f.port == 47_901), "{found:?}");
        assert!(found.iter().any(|f| f.port == 47_902), "the clashing name is renamed, not fatal: {found:?}");
        assert_eq!(first.status(), Some(0));
        assert_eq!(second.status(), Some(0));
        drop(first);
        drop(second);
    }
}
