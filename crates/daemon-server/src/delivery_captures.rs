// implements: delivery-captures
//! Checks a final delivery's captures against the description of its open pull requests before
//! the delivery is stored: the description is read once, from the provider, and compared with the
//! files the delivery attaches. The rules are the domain's; this only hands it what it needs.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use alondra_domain_model::delivery_captures::{self, AttachedFile, Content, Description};
use alondra_domain_model::{AttachmentRef, Command, DeliveryTarget, DomainError, DomainState, PrState, PullRequest, TaskId};
use alondra_engine_ports::github::Gh;
use alondra_engine_ports::stored_files::{self, Unopened};
use alondra_engine_ports::Runtime;
use alondra_domain_model::specs::{self, engine, Files as _};
use serde_json::Value;
use std::io::Read as _;

const QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){body}}}";

/// The code of a delivery refused because a description could not be read.
pub(crate) const UNREADABLE: &str = "pr_description_unreadable";

fn unreadable() -> DomainError {
    DomainError::new(UNREADABLE, "The pull request's description could not be read: deliver again in a moment.")
}

/// The description of `pr`, from the read every check of the delivery shares; asked on its own only
/// when that read does not hold it.
async fn description(gh: &dyn Gh, pr: &PullRequest) -> Result<String, DomainError> {
    let url = alondra_engine_ports::github::pr_url(&pr.host, &pr.repository, pr.number);
    if let Some(body) = gh.view(&url).await.and_then(|view| view["body"].as_str().map(str::to_owned)) {
        return Ok(body);
    }
    let (owner, name) = pr.repository.split_once('/').ok_or_else(unreadable)?;
    let host = alondra_domain_model::normalize_pr_host(&pr.host);
    let bytes = gh.pr_graphql(&host, owner, name, pr.number, QUERY).await.map_err(|_| unreadable())?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
    value["data"]["repository"]["pullRequest"]["body"].as_str().map(str::to_owned).ok_or_else(unreadable)
}

fn content(home: &Path, attachment: &AttachmentRef, roots: &[PathBuf]) -> Content {
    match stored_files::open_attachment(home, &attachment.content_reference, &attachment.content_digest, roots) {
        Ok(file) => {
            let mut header = Vec::with_capacity(16);
            let read = file.take(16).read_to_end(&mut header);
            if read.is_ok() && matches!(alondra_core::markdown::images::image_extension(&header), Some("png" | "jpg")) {
                Content::Image
            } else {
                Content::NotAnImage
            }
        }
        Err(Unopened::Missing) => Content::Missing,
        Err(Unopened::OutOfReach) => Content::OutOfReach,
        Err(Unopened::Forbidden) => Content::Forbidden,
    }
}

/// The names of the delivery's captures in the order its card shows them, when the delivery is a
/// final one with an open pull request; `None` for any other command.
pub(crate) async fn check(home: &Path, state: &DomainState, command: &Command, gh: &Arc<dyn Gh>, evidence: &[String]) -> Result<Option<Vec<String>>, DomainError> {
    let Command::PresentResult { task_id, interaction_id, targets, attachments, is_final: true, .. } = command else { return Ok(None) };
    if state.interactions.contains_key(interaction_id) {
        return Ok(None);
    }
    let prs: Vec<&PullRequest> = state
        .with_open_prs(task_id, targets)
        .iter()
        .filter_map(|target| match target {
            DeliveryTarget::PullRequest { pr_id, .. } => state.pull_requests.get(pr_id).filter(|pr| pr.state == PrState::Open),
            _ => None,
        })
        .collect();
    if prs.is_empty() {
        return Ok(None);
    }
    let roots = state.worktree_roots();
    let attached: Vec<AttachedFile> = attachments
        .iter()
        .map(|attachment| AttachedFile { name: attachment.name.clone(), bytes: attachment.bytes, content: content(home, attachment, &roots) })
        .collect();
    let mut captures: Vec<String> = vec![];
    let mut problems: Vec<String> = vec![];
    for pr in prs {
        let body = description(&**gh, pr).await?;
        let reading = delivery_captures::read(Description { host: &pr.host, repository: &pr.repository, body: &body }, &attached, evidence);
        for name in reading.captures {
            if !captures.contains(&name) {
                captures.push(name);
            }
        }
        for problem in reading.problems {
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    if problems.is_empty() {
        Ok(Some(captures))
    } else {
        Err(DomainError::new("delivery_captures_refused", problems.join("\n")))
    }
}

/// The attachments with the captures first, in the order the card shows them.
pub(crate) fn in_card_order(attachments: &mut Vec<AttachmentRef>, captures: &[String]) {
    let rank = |attachment: &AttachmentRef| captures.iter().position(|name| *name == attachment.name).unwrap_or(captures.len());
    attachments.sort_by_key(rank);
}

/// The paths the specs of the task's worktrees keep as committed evidence.
pub(crate) fn evidence(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> Vec<String> {
    let Some(port) = domain.ports().spec_worktrees() else { return vec![] };
    let mut patterns = vec![];
    for root in port.all(state, task) {
        let Ok(head) = port.head(&root) else { continue };
        let by_probata = specs::read_by_probata(&*head);
        for path in head.paths().into_iter().filter(|path| path.ends_with(".feature")) {
            let Some(bytes) = head.read(&path) else { continue };
            let named: Vec<String> = if by_probata {
                delivery_captures::evidence_patterns(&String::from_utf8_lossy(&bytes))
            } else {
                let Ok(spec) = engine::read_spec(&path, &bytes) else { continue };
                spec.scenarios.into_iter().filter_map(|scenario| scenario.judgment?.pattern).collect()
            };
            for pattern in named {
                if !patterns.contains(&pattern) {
                    patterns.push(pattern);
                }
            }
        }
    }
    patterns
}

#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
mod tests {
    use super::*;
    use alondra_domain_model::*;
    use alondra_domain_rules::Apply as _;
    use alondra_engine_ports::github::{GhFailure, Read};
    use serde_json::json;
    use std::sync::Mutex;

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

    fn execute(state: &mut DomainState, actor: Actor, command: Command) {
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("command-{}", state.revision).into(),
            expected_revision: state.revision,
            command,
        };
        state.execute(&actor, &envelope).unwrap();
    }

    fn state() -> DomainState {
        let mut state = DomainState::new("fixture");
        let node = || Actor::Agent { agent_id: "node".into() };
        execute(&mut state, Actor::System, Command::RegisterAgent { agent_id: "node".into(), name: "Node".into(), at: 0 });
        execute(&mut state, Actor::User { user_id: "user".into() }, Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        execute(&mut state, Actor::Orchestrator { generation: 0 }, Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: "task".into(), request_id: "request".into(),
            title: "Work".into(), agent_id: Some("node".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(LaunchPlan::new("node", "/fixture")),
        });
        execute(&mut state, node(), Command::StartTask { task_id: "task".into() });
        execute(&mut state, node(), Command::RegisterPr {
            task_id: "task".into(), pr_id: "pr-1".into(), host: "github.com".into(), repository: "ana/app".into(), number: 1,
            head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
        });
        state
    }

    fn delivery(attachments: Vec<AttachmentRef>) -> Command {
        Command::PresentResult {
            task_id: "task".into(), interaction_id: "delivery".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            attachments, checklist: vec![],
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-1".into(), head: String::new() }],
            card: CardSpec::delivery("Review changes", &[], true),
        }
    }

    /// The provider in memory: it answers every read with `body`, or fails, and counts the reads.
    struct Provider {
        body: Option<String>,
        reads: Mutex<usize>,
    }

    impl Gh for Provider {
        fn pr_graphql<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str, _: u64, _: &'a str) -> Read<'a, Result<Vec<u8>, GhFailure>> {
            *self.reads.lock().unwrap() += 1;
            let answer = self.body.as_ref().map(|body| json!({"data":{"repository":{"pullRequest":{"body":body}}}}).to_string().into_bytes());
            Box::pin(async move { answer.ok_or_else(|| GhFailure::Exit(Some(1), String::new())) })
        }

        fn view<'a>(&'a self, _: &'a str) -> Read<'a, Option<serde_json::Value>> {
            Box::pin(async { None })
        }
    }

    struct Fixture {
        home: crate::test_support::Directory,
        provider: Arc<Provider>,
    }

    impl Fixture {
        fn new(body: Option<&str>) -> Self {
            let home = crate::test_support::Directory::new();
            std::fs::create_dir_all(home.join("files")).unwrap();
            Self { home, provider: Arc::new(Provider { body: body.map(str::to_owned), reads: Mutex::new(0) }) }
        }

        fn attach(&self, name: &str, content: &[u8], bytes: Option<u64>) -> AttachmentRef {
            let stored = self.home.join("files").join(name);
            std::fs::write(&stored, content).unwrap();
            let mut attachment = alondra_engine_ports::stored_files::attachment_ref(&self.home, name.into(), name.into(), &stored).unwrap();
            attachment.bytes = bytes.unwrap_or(attachment.bytes);
            attachment
        }

        async fn check(&self, attachments: Vec<AttachmentRef>, evidence: &[String]) -> Result<Option<Vec<String>>, DomainError> {
            let gh: Arc<dyn Gh> = self.provider.clone();
            check(&self.home, &state(), &delivery(attachments), &gh, evidence).await
        }

        fn reads(&self) -> usize {
            *self.provider.reads.lock().unwrap()
        }
    }

    fn upload(name: &str, number: usize) -> String {
        format!("![{name}](https://github.com/user-attachments/assets/8733a0a1-a6c6-4bec-8c78-c7097ea7598{:x})\n", number % 16)
    }

    fn shots() -> Vec<String> {
        (0..39).map(|n| format!("shot-{n:02}.png")).collect()
    }

    // spec: delivery-captures/gate/uploads-attached [unit]
    #[tokio::test]
    async fn thirty_nine_uploaded_images_all_attached_are_accepted_in_the_descriptions_order() {
        let names = shots();
        let body: String = names.iter().enumerate().map(|(n, name)| upload(name, n)).collect();
        let fixture = Fixture::new(Some(&body));
        let mut attached: Vec<AttachmentRef> = names.iter().map(|name| fixture.attach(name, PNG, None)).collect();
        attached.reverse();
        assert_eq!(fixture.check(attached, &[]).await.unwrap(), Some(names));
    }

    // spec: delivery-captures/gate/upload-not-attached [unit]
    #[tokio::test]
    async fn an_upload_the_delivery_does_not_attach_refuses_it_with_the_texts_of_the_spec() {
        let fixture = Fixture::new(Some(&upload("home-en-dark.png", 1)));
        let error = fixture.check(vec![], &[]).await.unwrap_err();
        assert_eq!(error.message, "The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result.");
    }

    // spec: delivery-captures/gate/not-an-image [unit]
    #[tokio::test]
    async fn an_attached_capture_whose_content_is_text_is_refused() {
        let fixture = Fixture::new(Some(&upload("home.png", 1)));
        let text = fixture.attach("home.png", b"not an image at all", None);
        assert_eq!(fixture.check(vec![text], &[]).await.unwrap_err().message, "home.png is not a PNG or JPEG image: upload and attach it as one of those.");
    }

    // spec: delivery-captures/gate/too-large [unit]
    #[tokio::test]
    async fn an_attached_capture_over_ten_megabytes_is_refused() {
        let fixture = Fixture::new(Some(&upload("home.png", 1)));
        let big = fixture.attach("home.png", PNG, Some(10 * 1024 * 1024 + 1));
        assert_eq!(fixture.check(vec![big], &[]).await.unwrap_err().message, "home.png is larger than 10 MB: upload and attach a smaller file.");
    }

    // spec: delivery-captures/gate/at-most-100 [unit]
    #[tokio::test]
    async fn a_hundred_captures_are_accepted_and_a_hundred_and_one_are_refused() {
        for (count, refused) in [(100, false), (101, true)] {
            let names: Vec<String> = (0..count).map(|n| format!("shot-{n:03}.png")).collect();
            let body: String = names.iter().enumerate().map(|(n, name)| upload(name, n)).collect();
            let fixture = Fixture::new(Some(&body));
            let attached = names.iter().map(|name| fixture.attach(name, PNG, None)).collect();
            let outcome = fixture.check(attached, &[]).await;
            match refused {
                false => assert_eq!(outcome.unwrap().map(|captures| captures.len()), Some(100)),
                true => assert_eq!(outcome.unwrap_err().message, "The delivery has 101 captures; at most 100: remove some from the pull request and from the final result."),
            }
        }
    }

    // spec: delivery-captures/gate/repository-file-refused [unit]
    #[tokio::test]
    async fn a_capture_linked_from_the_repository_creates_no_card_unless_a_spec_keeps_it() {
        let fixture = Fixture::new(Some("![a](https://github.com/ana/app/raw/feature/docs/captures/a.png)"));
        assert_eq!(fixture.check(vec![], &[]).await.unwrap_err().code, "delivery_captures_refused");
        let evidence = ["docs/captures/*.png".to_owned()];
        assert_eq!(fixture.check(vec![], &evidence).await.unwrap(), Some(vec![]));
    }

    // spec: delivery-captures/gate/spec-evidence-allowed [unit]
    #[tokio::test]
    async fn the_evidence_of_a_spec_may_stay_in_the_repository() {
        let fixture = Fixture::new(Some("![refund](specs/billing/captures/refund-en.png)"));
        let evidence = ["specs/billing/captures/*.png".to_owned()];
        assert_eq!(fixture.check(vec![], &evidence).await.unwrap(), Some(vec![]));
    }

    // spec: delivery-captures/gate/other-images-ignored [unit]
    #[tokio::test]
    async fn a_badge_is_not_a_capture() {
        let fixture = Fixture::new(Some("![build](https://img.shields.io/badge/build-passing-green.svg)"));
        assert_eq!(fixture.check(vec![], &[]).await.unwrap(), Some(vec![]));
    }

    // spec: delivery-captures/gate/upload-without-name [unit]
    #[tokio::test]
    async fn an_upload_with_an_empty_alt_text_is_refused_with_its_position() {
        let body = format!("{}{}{}", upload("a.png", 1), upload("b.png", 2), upload("", 3));
        let fixture = Fixture::new(Some(&body));
        let attached = vec![fixture.attach("a.png", PNG, None), fixture.attach("b.png", PNG, None)];
        assert_eq!(fixture.check(attached, &[]).await.unwrap_err().message, "Image 3 of the pull request has no file name: write the file's name as its alt text.");
    }

    // spec: delivery-captures/gate/provider-without-uploads [unit]
    #[tokio::test]
    async fn names_without_images_take_the_attached_order() {
        let fixture = Fixture::new(Some("Seen in Alondra: home-en-light.png, home-es-dark.png"));
        let attached = vec![fixture.attach("home-es-dark.png", PNG, None), fixture.attach("home-en-light.png", PNG, None)];
        assert_eq!(fixture.check(attached, &[]).await.unwrap(), Some(vec!["home-es-dark.png".to_owned(), "home-en-light.png".to_owned()]));
    }

    // spec: delivery-captures/gate/description-unreadable [unit]
    #[tokio::test]
    async fn a_provider_that_does_not_answer_refuses_the_delivery_to_try_again() {
        let fixture = Fixture::new(None);
        let error = fixture.check(vec![], &[]).await.unwrap_err();
        assert_eq!((error.code.as_str(), error.message.as_str()), ("pr_description_unreadable", "The pull request's description could not be read: deliver again in a moment."));
    }

    // spec: delivery-captures/gate/reads-once [unit]
    #[tokio::test]
    async fn the_description_is_read_once_however_many_images_it_shows() {
        let names = shots();
        let body: String = names.iter().enumerate().map(|(n, name)| upload(name, n)).collect();
        let fixture = Fixture::new(Some(&body));
        let attached = names.iter().map(|name| fixture.attach(name, PNG, None)).collect();
        fixture.check(attached, &[]).await.unwrap();
        assert_eq!(fixture.reads(), 1);
    }

    #[test]
    fn the_card_lists_the_captures_first_in_the_order_of_the_description() {
        let fixture = Fixture::new(None);
        let mut attached = vec![fixture.attach("report.md", b"text", None), fixture.attach("b.png", PNG, None), fixture.attach("a.png", PNG, None)];
        in_card_order(&mut attached, &["a.png".to_owned(), "b.png".to_owned()]);
        assert_eq!(attached.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a.png", "b.png", "report.md"]);
    }
}
