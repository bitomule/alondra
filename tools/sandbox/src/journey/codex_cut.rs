// implements: task-flow/codex-cut
//! The world of a task Codex keeps cutting: its node runs on the Codex double (`agent-host/fake-codex.py`
//! in `cuts_turns`, which `make tui-sandbox SANDBOX_CODEX_MODE=cuts_turns` sets up). The reviewer
//! stops its first turn, every later turn ends interrupted without a reason, and after Alondra sent
//! it on twice the user meets the card «Codex cut the turn 3 times».
use anyhow::{Result, bail};

use super::{Report, User, steps::*};
use crate::{fake::Fakes, sandbox::Sandbox};

pub fn run(sandbox: &Sandbox) -> Result<()> {
    if !sandbox.mac(1)?.mac.home.join("codex-backend.json").exists() {
        bail!("Mac 1 has no Codex double: start the sandbox with SANDBOX_CODEX_MODE=cuts_turns");
    }
    let fakes = Fakes::open(&sandbox.dir)?;
    let mut report = Report::new(sandbox.dir.join("codex-cut"))?;
    let user = User::paired(sandbox, "codex-cut", 1, false)?;
    report.case("codex-cut", "A task Codex cut three times", |report| {
        let mut script = task_script("req-cache", "t-cache", "Free disk space on the build machine");
        script.tasks[0].model = Some("codex/fixture-model".into());
        request(report, &fakes, &user, &script, "Free disk space on the build machine")?;
        wait(report, "Codex cuts the turn of t-cache 3 times and the user meets the card", || {
            let inbox = user.inbox()?;
            let titles: Vec<String> = inbox.iter().filter_map(|id| user.view(&format!("card:{id}")).ok()).filter_map(|view| view["title"].as_str().map(str::to_owned)).collect();
            let cut = titles.iter().any(|title| title.starts_with("Codex cut the turn") || title.starts_with("Codex ha cortado el turno"));
            Ok((cut.then_some(()), format!("t-cache reads {:?}; inbox {titles:?}", user.task_state("t-cache").unwrap_or_default())))
        })
    });
    let summary = std::fs::read_to_string(sandbox.dir.join("codex-cut/journeys.md"))?;
    if summary.contains("❌") {
        bail!("seeding the Codex cut failed:\n{summary}");
    }
    println!("Seeded a task Codex cut three times: its card waits in the inbox.");
    Ok(())
}
