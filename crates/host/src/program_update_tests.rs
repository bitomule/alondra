// implements: program-updates
use super::*;

struct Fake {
    processes: Option<Vec<Process>>,
    settings: Option<&'static str>,
}

impl Host for Fake {
    fn launcher(&self, _: Program) -> Option<PathBuf> {
        None
    }
    fn version(&self, _: &Path) -> Option<String> {
        None
    }
    fn update(&self, _: &UpdateCommand, _: &Path, _: &mut dyn FnMut(u32)) -> Ran {
        Ran::Succeeded
    }
    fn processes(&self) -> Option<Vec<Process>> {
        self.processes.clone()
    }
    fn born(&self, _: u32) -> Option<u64> {
        None
    }
    fn claude_settings(&self) -> Option<String> {
        self.settings.map(str::to_owned)
    }
}

fn found(program: Program, real: &str) -> Found {
    let real = PathBuf::from(real);
    Found { program, launcher: PathBuf::from("/Users/ana/.local/bin").join(program.command()), install: detect(program, &real), real }
}

const CLAUDE_OWN: &str = "/Users/ana/.local/share/claude/versions/2.1.354";
const CLAUDE_NPM: &str = "/opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/bin/claude.exe";
const CLAUDE_CASK: &str = "/opt/homebrew/Caskroom/claude-code/2.1.354/claude";
const CODEX_OWN: &str = "/Users/ana/.codex/packages/standalone/releases/0.163.0-aarch64-apple-darwin/bin/codex";
const CODEX_NPM: &str = "/opt/homebrew/lib/node_modules/@openai/codex/bin/codex.js";
const CODEX_CASK: &str = "/opt/homebrew/Caskroom/codex/0.163.0/bin/codex";
const AGY_OWN: &str = "/Users/ana/.local/bin/agy";
const AGY_CASK: &str = "/opt/homebrew/Caskroom/antigravity-cli/1.6.4,4620199824064512/.homebrew-command-wrappers/agy";

#[test]
fn each_kind_of_install_has_one_command_and_says_whether_it_replaces_the_program() {
    let own = |program: Program| format!("/Users/ana/.local/bin/{} update", program.command());
    let brew = |cask: &str| format!("/opt/homebrew/bin/brew upgrade --cask {cask}");
    for (program, real, replaces, expected) in [
        (Program::ClaudeCode, CLAUDE_OWN, false, own(Program::ClaudeCode)),
        (Program::ClaudeCode, CLAUDE_NPM, true, own(Program::ClaudeCode)),
        (Program::ClaudeCode, CLAUDE_CASK, true, brew("claude-code")),
        (Program::Codex, CODEX_OWN, false, own(Program::Codex)),
        (Program::Codex, CODEX_NPM, true, own(Program::Codex)),
        (Program::Codex, CODEX_CASK, true, brew("codex")),
        (Program::Antigravity, AGY_OWN, true, own(Program::Antigravity)),
        (Program::Antigravity, AGY_CASK, true, brew("antigravity-cli")),
    ] {
        let found = found(program, real);
        let command = update_command(&found).expect(real);
        assert_eq!(format!("{} {}", command.program.display(), command.args.join(" ")), expected, "{real}");
        assert_eq!(found.install.replaces_in_use(program), replaces, "{real}");
    }
}

#[test]
fn an_install_alondra_does_not_know_has_no_command() {
    for (program, real) in [
        (Program::Codex, "/Users/ana/bin/codex"),
        (Program::Codex, "/opt/homebrew/Caskroom/other/1/codex"),
        (Program::ClaudeCode, CODEX_CASK),
        (Program::Antigravity, "/Users/ana/bin/agy"),
    ] {
        assert_eq!(update_command(&found(program, real)), None, "{real}");
    }
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join(".local/bin/agy");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    assert_eq!(detect(Program::Antigravity, &script), Install::Unknown);
}

#[test]
fn claude_follows_the_channel_of_its_cask_or_of_its_settings() {
    let stable = Fake { processes: None, settings: Some(r#"{"autoUpdatesChannel":"stable"}"#) };
    let unset = Fake { processes: None, settings: None };
    assert_eq!(channel(&stable, &found(Program::ClaudeCode, CLAUDE_OWN)), Channel::Stable);
    assert_eq!(channel(&unset, &found(Program::ClaudeCode, CLAUDE_NPM)), Channel::Latest);
    assert_eq!(channel(&unset, &found(Program::ClaudeCode, CLAUDE_CASK)), Channel::Stable);
    let latest = "/opt/homebrew/Caskroom/claude-code@latest/2.1.358/claude";
    assert_eq!(channel(&stable, &found(Program::ClaudeCode, latest)), Channel::Latest);
    assert_eq!(channel(&stable, &found(Program::Codex, CODEX_OWN)), Channel::Latest);
}

fn process(pid: u32, parent: u32, path: &str) -> Process {
    Process { pid, parent, path: path.into() }
}

#[test]
fn only_a_process_alondra_did_not_start_counts_as_another_window() {
    let ours = [process(10, 1, "/usr/local/bin/node"), process(11, 10, CODEX_CASK), process(12, 11, CODEX_CASK)];
    let used = |extra: Option<Process>, real| {
        let processes = ours.iter().cloned().chain(extra).collect();
        used_by_another(&Fake { processes: Some(processes), settings: None }, &found(Program::Codex, real), &[10])
    };
    assert!(!used(None, CODEX_CASK));
    assert!(used(Some(process(20, 1, CODEX_CASK)), CODEX_CASK));
    assert!(used(Some(process(20, 1, "codex")), CODEX_CASK), "started by its name");
    assert!(used(Some(process(20, 1, "/opt/homebrew/Caskroom/codex/0.163.0/bin/codex-code-mode-host")), CODEX_CASK));
    assert!(used(Some(process(20, 1, "/opt/homebrew/lib/node_modules/@openai/codex-darwin-arm64/vendor/codex")), CODEX_NPM));
    assert!(!used(Some(process(20, 1, "/usr/bin/ssh")), CODEX_CASK));
    assert!(used_by_another(&Fake { processes: None, settings: None }, &found(Program::Codex, CODEX_CASK), &[]));
}

#[test]
fn a_process_listing_is_read_with_its_parents_and_paths_with_spaces() {
    assert_eq!(listed("    1     0 /sbin/launchd\n  321     1 /Applications/My App/codex\n"),
        [process(1, 0, "/sbin/launchd"), process(321, 1, "/Applications/My App/codex")]);
}

#[test]
fn an_updater_is_told_by_its_exit_status_and_keeps_its_output() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("update.log");
    let shell = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    };
    let mut started = Vec::new();
    let failed = run_updater(shell("echo 'No space' >&2; exit 1"), &log, Duration::from_secs(30), &mut |pid| started.push(pid));
    assert_eq!(failed, Ran::Failed("No space\n".into()));
    assert_eq!(run_updater(shell("exit 0"), &log, Duration::from_secs(30), &mut |_| {}), Ran::Succeeded);
    assert_eq!(started.len(), 1);
}

#[test]
fn an_updater_that_never_finishes_is_cut_at_its_timeout() {
    let home = tempfile::tempdir().unwrap();
    let mut sleep = Command::new("/bin/sleep");
    sleep.arg("30");
    let ran = run_updater(sleep, &home.path().join("update.log"), Duration::from_millis(300), &mut |_| {});
    assert_eq!(ran, Ran::TimedOut);
}
