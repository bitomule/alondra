use super::*;

fn row(id: &str, email: Option<&str>, state: AccountState) -> Row {
    Row { antigravity: None,
        provider: Provider::Claude,
        id: AccountId::parse(id).unwrap(), name: id.to_uppercase(), enabled: true, default: id == "default",
        billing: AccountBilling::default(), state, email: email.map(str::to_owned), plan: Some("max".into()), profile: None,
    }
}

#[test]
fn the_list_shows_name_email_plan_and_state_and_never_a_folder() {
    let mut payg = row("api", Some("api@example.org"), AccountState::SignedIn);
    payg.billing = AccountBilling::PayPerUse;
    let listed = lines(&[row("default", Some("me@example.org"), AccountState::SignedIn), row("work", None, AccountState::SignedOut), payg]);
    let english = ["DEFAULT  me@example.org · max · signed in", "WORK     max · signed out", "API      api@example.org · pay per use · signed in"];
    let spanish = ["DEFAULT  me@example.org · max · con sesión", "WORK     max · sin sesión", "API      api@example.org · pago por uso · con sesión"];
    assert!(listed == english || listed == spanish, "{listed:?}");
    let mut unnamed = row("default", None, AccountState::SignedOut);
    unnamed.name = "Default".into();
    let shown = lines(&[unnamed, row("work", None, AccountState::SignedOut)]);
    assert!(shown[0].starts_with("Default  ") || shown[0].starts_with("Principal  "), "{shown:?}");
    assert!(shown[1].starts_with("WORK "), "{shown:?}");
    assert!(listed.iter().all(|line| !line.contains('/')));
}

#[test]
fn the_daemons_listing_is_read_with_the_file_section_as_it_is() {
    let body = json!({
        "version": "abc",
        "config": {"distribution": {"policy": "margin", "reserve": 0.9, "move_when_exhausted": false},
            "claude": [{"id": "work", "name": "Work"}, {"id": "default", "name": "Personal"}]},
        "accounts": [
            {"provider": "claude", "id": "work", "name": "Work", "enabled": true, "default": false, "billing": {"kind": "subscription"}, "state": "signed_out", "email": null, "plan": null},
            {"provider": "claude", "id": "default", "name": "Personal", "enabled": true, "default": true, "billing": {"kind": "subscription"}, "state": "signed_in", "email": "me@example.org", "plan": "max"},
        ],
    });
    let listing: Listing = serde_json::from_value(body).unwrap();
    assert_eq!(listing.find("personal").unwrap().id.as_str(), "default");
    assert_eq!(listing.find("work").unwrap().state, AccountState::SignedOut);
    assert!(listing.find("nobody").is_err());
    let without = listing.without(&AccountId::parse("work").unwrap());
    assert_eq!(without.claude.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["default"], "the default keeps its place in the file");
}

/// Serves `answers` one connection each, in order, and keeps the method and path of every request.
fn fake_daemon(answers: Vec<Value>) -> (Client, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = crate::test_client(format!("http://{}", listener.local_addr().unwrap()));
    let server = std::thread::spawn(move || answers.into_iter().map(|answer| {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut bytes = Vec::new();
        let request = loop {
            let mut buffer = [0; 4096];
            let count = stream.read(&mut buffer).unwrap(); assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]).into_owned();
                let size: usize = headers.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|size| size.trim().parse().unwrap())).unwrap_or(0);
                if bytes.len() >= end + 4 + size {
                    let line = headers.lines().next().unwrap().rsplit_once(' ').unwrap().0.to_owned();
                    break if line.starts_with("POST ") { format!("{line} {}", String::from_utf8_lossy(&bytes[end + 4..end + 4 + size])) } else { line };
                }
            }
        };
        let body = answer.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        request
    }).collect());
    (client, server)
}

#[test]
fn adding_an_account_registers_it_and_tells_the_providers_own_command_without_signing_in() {
    crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
    let config = |codex: Value| json!({"connected": ["claude", "codex"], "distribution": {"policy": "chain", "reserve": 0.9, "move_when_exhausted": false, "order": [{"provider": "claude", "account": "default"}, {"provider": "codex", "account": "default"}]}, "claude": [], "codex": codex});
    let account = |id: &str, name: &str, state: &str, profile: Option<&str>| json!({"provider": "codex", "id": id, "name": name, "enabled": true, "default": id == "default",
        "billing": {"kind": "subscription"}, "state": state, "email": null, "plan": null, "profile": profile});
    let before = json!({"version": "v1", "config": config(json!([])), "supported_providers": ["claude", "codex"],
        "accounts": [account("default", "Default", "signed_in", None)]});
    let after = json!({"version": "v2", "config": config(json!([{"id": "work", "name": "Work"}])), "supported_providers": ["claude", "codex"],
        "accounts": [account("default", "Default", "signed_in", None), account("work", "Work", "signed_out", Some("~/.alondra/provider-accounts/codex/work"))]});
    let (client, server) = fake_daemon(vec![before, after]);
    let lines = add_with(&client, Provider::Codex, "Work", None).unwrap();
    assert_eq!(server.join().unwrap(), ["GET /settings/accounts?capabilities=provider_accounts", "PUT /settings/accounts?capabilities=provider_accounts"],
        "the account is only written to the settings: no sign-in action reaches the daemon");
    assert_eq!(lines, ["Added Work: signed out", "On the Mac, run CODEX_HOME=~/.alondra/provider-accounts/codex/work codex login"]);
}

#[test]
fn reading_the_accounts_declares_the_capability_so_the_daemon_keeps_codex_rows() {
    let codex = json!({"provider": "codex", "id": "default", "name": "Default", "enabled": true, "default": true, "state": "signed_in"});
    let (client, server) = fake_daemon(vec![json!({"accounts": [codex.clone()]})]);
    assert_eq!(accounts(&client), Some(json!([codex])));
    assert_eq!(server.join().unwrap(), ["GET /settings/accounts?capabilities=provider_accounts"]);
}

#[test]
fn every_accounts_verb_parses_and_only_list_takes_json() {
    use clap::Parser as _;
    let parse = |args: &[&str]| crate::args::Cli::try_parse_from(std::iter::once("alondra").chain(args.iter().copied()));
    for verb in ["add", "enable", "disable", "remove"] {
        assert!(parse(&["accounts", verb, "My", "Work"]).is_ok(), "{verb}");
        assert!(parse(&["accounts", verb]).is_err(), "{verb} needs a name");
    }
    assert!(parse(&["accounts", "list"]).is_ok());
    assert!(parse(&["accounts", "folder"]).is_err());
    assert!(parse(&["accounts", "login", "Work"]).is_err(), "Alondra never signs in to a provider");
    assert!(crate::args::takes_json(parse(&["accounts", "list"]).unwrap().command.as_ref()));
    assert!(!crate::args::takes_json(parse(&["accounts", "add", "Work"]).unwrap().command.as_ref()));
}

#[test]
fn moving_to_another_account_says_whether_it_is_on_and_its_risk() {
    let english = ["Move a node to another account when its own reaches its limit: off",
        "Anthropic doesn't say whether switching accounts when one reaches its limit is allowed."];
    let spanish = ["Mover un nodo a otra cuenta cuando la suya llega al límite: desactivado",
        "Anthropic no dice si cambiar de cuenta al llegar al límite está permitido."];
    let off = moving_lines(false);
    assert!(off == english || off == spanish, "{off:?}");
    let on = moving_lines(true);
    assert!(on[0].ends_with(": on") || on[0].ends_with(": activado"), "{on:?}");
}

// spec: antigravity-keys/key/cli-names-the-account
#[test]
fn set_key_names_an_antigravity_account_by_its_id_or_its_name_and_never_falls_back_to_claude() {
    assert_eq!(named_account(Provider::Claude, "antigravity/studio"), (Provider::Antigravity, "studio".into()));
    assert_eq!(named_account(Provider::Claude, " antigravity/My Lab "), (Provider::Antigravity, "My Lab".into()), "a name with capitals and spaces keeps its provider");
    assert_eq!(named_account(Provider::Antigravity, "Studio"), (Provider::Antigravity, "Studio".into()));
    assert_eq!(named_account(Provider::Claude, "nowhere/x"), (Provider::Claude, "nowhere/x".into()), "an unknown prefix is part of the name");
}

// spec: antigravity-keys/key/cli-reads-the-key
#[test]
fn a_key_is_asked_on_a_terminal_only_when_asking_is_allowed_and_read_from_a_pipe_always() {
    assert_eq!(key_prompt(true, true), Some(true));
    assert_eq!(key_prompt(true, false), None, "--no-input never waits on a terminal");
    assert_eq!(key_prompt(false, false), Some(false), "a piped key needs nobody");
    assert_eq!(key_prompt(false, true), Some(false));
}

/// The accounts screen the daemon draws for the terminal, with "studio" and its key.
fn accounts_view() -> Value {
    use alondra_core::antigravity_account::{Access, Settings};
    let mut state = alondra_domain_model::DomainState::new("epoch");
    state.accounts = vec![AccountStatus {
        antigravity: Some(alondra_core::accounts::AntigravityStatus::of(&Settings::of(Access::ApiKey), true)), provider: Provider::Antigravity,
        id: AccountId::parse("studio").unwrap(), name: "Studio".into(), state: AccountState::SignedIn, native_identity: None, email: None, plan: None,
        billing: AccountBilling::PayPerUse, sign_ins: 1, profile: None,
    }];
    let index = alondra_domain_model::ReadIndex::build(&state);
    let live = alondra_view_model::LiveSnapshot::default();
    let context = alondra_view_model::RenderContext { domain: &state, index: &index, live: &live, client: alondra_view_model::Client::Tui,
        lang: alondra_view_model::Lang::En, transport: alondra_view_model::Transport::Loopback, cursor: "c", rendered_at: "" };
    serde_json::to_value(alondra_views::build("accounts", context).unwrap()).unwrap()
}

// spec: antigravity-keys/key/removing-a-key-with-set-key-asks-for-no-key
#[test]
fn set_key_clear_sends_the_removal_and_no_key() {
    use clap::Parser as _;
    crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
    assert!(crate::args::Cli::try_parse_from(["alondra", "accounts", "set-key", "antigravity/studio", "--clear"]).is_ok());
    let listing = |key_set: bool, state: &str| json!({"version": "v1", "supported_providers": ["claude", "antigravity"],
        "config": {"distribution": {"policy": "margin", "reserve": 0.9, "move_when_exhausted": false}, "claude": []},
        "accounts": [{"provider": "antigravity", "id": "studio", "name": "Studio", "enabled": true, "default": false, "state": state,
            "antigravity": {"access": "api_key", "key_set": key_set}}]});
    let (client, server) = fake_daemon(vec![listing(true, "signed_in"), accounts_view(), json!({"outcome": "applied"}), listing(false, "signed_out")]);

    let said = set_key_with(&client, || client.clone(), Provider::Claude, "antigravity/studio", true, true).unwrap();

    assert!(said.starts_with("Removed the key of Studio"), "{said}");
    let requests = server.join().unwrap();
    let sent: Value = serde_json::from_str(requests[2].strip_prefix("POST /actions ").expect("the action")).unwrap();
    assert!(sent["action_id"].as_str().unwrap().starts_with("account_credential:studio@"), "{sent}");
    assert_eq!((&sent["option_id"], &sent["input"]), (&json!("clear"), &json!({})), "no key goes with it");
}
