use super::*;

// spec: antigravity-keys/key-file/written-whole-and-private [unit]
// spec: antigravity-keys/key/invalid-key-is-refused [unit]
// spec: antigravity-keys/key/default-account-keeps-no-key [unit]
// spec: antigravity-keys/key/removing-the-account-removes-its-key [unit]
#[test]
fn the_key_is_kept_in_a_0600_file_replaced_whole_whatever_the_umask() {
    let root = Directory::new();
    let home = root.join("alondra");
    prepare(&home, &work(), &root.join("gemini")).unwrap();
    let path = home.join("provider-accounts/antigravity/work").join(KEY_FILE);
    let previous = unsafe { libc::umask(0o000) };
    let written = set_key(&home, &work(), Some(&Secret::new("AIza-first".into())));
    let rewritten = set_key(&home, &work(), Some(&Secret::new("AIza-second".into())));
    unsafe { libc::umask(previous) };
    written.unwrap();
    rewritten.unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(key(&home, &work()).unwrap().unwrap().expose(), "AIza-second");
    assert!(key_set(&home, &work()));
    let folder = path.parent().unwrap();
    assert_eq!(fs::read_dir(folder).unwrap().filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().contains(KEY_FILE)).count(), 1, "no staged copy is left");
    let mut folders = vec![folder.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && entry.path() != path {
                assert!(!fs::read_to_string(entry.path()).unwrap_or_default().contains("AIza"), "{} holds a copy of the key", entry.path().display());
            }
        }
    }
    let stray = folder.join(format!(".{KEY_FILE}.cut-short"));
    fs::write(&stray, "AIza-left-behind").unwrap();
    set_key(&home, &work(), None).unwrap();
    assert!(!stray.exists(), "clearing removes a copy a write cut short left behind");
    set_key(&home, &work(), Some(&Secret::new("AIza-second".into()))).unwrap();
    assert!(set_key(&home, &work(), Some(&Secret::new("has space".into()))).is_err());
    assert!(set_key(&home, &work(), Some(&Secret::new(String::new()))).is_err());
    set_key(&home, &work(), None).unwrap();
    assert!(!path.exists() && !key_set(&home, &work()));
    assert!(key(&home, &work()).unwrap().is_none());
    set_key(&home, &work(), None).unwrap();
    assert!(set_key(&home, &AccountKey::native(Provider::Antigravity), Some(&Secret::new("k".into()))).is_err(), "the default account keeps no key");
    set_key(&home, &work(), Some(&Secret::new("AIza-third".into()))).unwrap();
    remove(&home, &work()).unwrap();
    assert!(!path.exists(), "removing the account removes its key");
}

// spec: antigravity-keys/key-file/links-are-never-followed [unit]
#[test]
fn a_linked_or_shared_key_file_is_never_read_or_written_through() {
    let root = Directory::new();
    let home = root.join("alondra");
    prepare(&home, &work(), &root.join("gemini")).unwrap();
    let path = home.join("provider-accounts/antigravity/work").join(KEY_FILE);
    let outside = root.join("outside");
    fs::write(&outside, "not a key").unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    assert!(key(&home, &work()).is_err());
    assert!(set_key(&home, &work(), Some(&Secret::new("AIza".into()))).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "not a key");
    let private = root.join("private-key");
    fs::write(&private, "AIza-outside").unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&private, &path).unwrap();
    assert!(key(&home, &work()).is_err(), "a link is refused even to a private file holding a valid key");
    fs::remove_file(&path).unwrap();
    fs::write(&path, "AIza").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(key(&home, &work()).is_err(), "a key others can read is refused");
}

// spec: antigravity-keys/key-file/never-printed [unit]
#[test]
fn a_secret_never_prints() {
    let secret = Secret::new("AIza-visible".into());
    assert!(!format!("{secret:?}").contains("AIza"));
}
