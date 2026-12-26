//! A final delivery arriving through the daemon's command path, the one a node's result takes:
//! what its pull request's description shows is checked against what it attaches before anything
//! is stored.
use super::Kernel as _;
use crate::domain_api::execute_command;
use crate::principal::Principal;
use alondra_domain_model::specs::Files;
use alondra_domain_model::*;
use alondra_engine_doubles::github::Offline;
use alondra_engine_ports::github::{Fetch, Gh, GhFailure, GitHub, GitHubImages, Read};
use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

/// The provider in memory: it answers every description read with `body` (or fails) and counts
/// the reads and the image fetches.
struct Provider {
    body: Option<String>,
    reads: Mutex<usize>,
    image_fetches: Mutex<usize>,
}

impl Gh for Provider {
    fn pr_graphql<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str, _: u64, _: &'a str) -> Read<'a, Result<Vec<u8>, GhFailure>> {
        *self.reads.lock().unwrap() += 1;
        let answer = self.body.as_ref().map(|body| json!({"data":{"repository":{"pullRequest":{"body":body}}}}).to_string().into_bytes());
        Box::pin(async move { answer.ok_or_else(|| GhFailure::Exit(Some(1), String::new())) })
    }

    fn view<'a>(&'a self, _: &'a str) -> Read<'a, Option<Value>> {
        Box::pin(async { None })
    }
}

impl GitHubImages for Provider {
    fn size<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str, _: &'a str) -> Fetch<'a, u64> {
        *self.image_fetches.lock().unwrap() += 1;
        Offline.size("", "", "", "")
    }
    fn file<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str, _: &'a str) -> Fetch<'a, Vec<u8>> {
        *self.image_fetches.lock().unwrap() += 1;
        Offline.file("", "", "", "")
    }
    fn repository<'a>(&'a self, _: &'a str, _: &'a str) -> Fetch<'a, ()> {
        *self.image_fetches.lock().unwrap() += 1;
        Offline.repository("", "")
    }
    fn body_html<'a>(&'a self, _: &'a str, _: &'a str, _: u64) -> Fetch<'a, String> {
        *self.image_fetches.lock().unwrap() += 1;
        Offline.body_html("", "", 0)
    }
    fn download<'a>(&'a self, _: &'a str) -> Fetch<'a, Vec<u8>> {
        *self.image_fetches.lock().unwrap() += 1;
        Offline.download("")
    }
}

#[derive(Clone)]
struct Tree(BTreeMap<String, Vec<u8>>);

impl Files for Tree {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

/// One worktree whose last commit holds `tree`, as its base branch does; nothing else of git is answered.
struct Worktree(Tree);

impl SpecWorktrees for Worktree {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { Some("/worktree".into()) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { Some("/repository".into()) }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> { vec!["/worktree".into()] }
    fn head(&self, _: &Path) -> Result<SpecSource, String> { Ok(Box::new(self.0.clone())) }
    fn base(&self, _: &Path) -> Result<SpecSource, String> { Ok(Box::new(self.0.clone())) }
    fn head_commit(&self, _: &Path) -> Result<String, String> { Ok(HEAD.into()) }
    fn commit(&self, _: &Path, _: &str) -> Result<SpecSource, String> { Ok(Box::new(self.0.clone())) }
    fn base_commit(&self, _: &Path, _: &str) -> Result<String, String> { Ok(HEAD.into()) }
    fn merge_base(&self, _: &Path, _: &str, _: &str) -> Result<String, String> { Ok(HEAD.into()) }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(None) }
    fn file(&self, _: &Path, path: &str, _: usize) -> Result<Vec<u8>, String> { Err(format!("{path} is not read here")) }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
}

struct World {
    home: crate::test_support::Directory,
    daemon: Arc<crate::domain_bootstrap::DomainDaemon>,
    provider: Arc<Provider>,
    headers: HeaderMap,
    view: Arc<crate::client_routes::FakePrView>,
}

/// What came back of a delivery: its HTTP status and the JSON it answered.
struct Reply {
    status: StatusCode,
    body: Value,
}

impl World {
    /// A daemon whose task `task` has an open pull request `ana/app#1`, on a provider that shows
    /// `description` (or does not answer when it is `None`).
    fn new(description: Option<&str>) -> Self {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(home.join("files")).unwrap();
        drop(crate::engine_tests::open(&home).unwrap());
        let daemon = crate::domain_bootstrap::DomainDaemon::open(&home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let provider = Arc::new(Provider { body: description.map(str::to_owned), reads: Mutex::new(0), image_fetches: Mutex::new(0) });
        let offline = Arc::new(Offline);
        daemon.domain().ports().provide(Arc::new(GitHub { observer: offline.clone(), merger: offline, images: provider.clone(), reads: provider.clone() }));
        let view = Arc::new(crate::client_routes::FakePrView::default());
        view.answer(Some(json!({"state": "OPEN", "headRefOid": HEAD, "baseRefName": "main", "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN"})));
        daemon.client().use_pr_view(view.clone());
        let world = Self { home, daemon, provider, headers: HeaderMap::new(), view };
        world.seed();
        let token = world.daemon.domain().kernel().issue(Principal::Agent { session_id: "node".into(), task_binding: None, provider_agent_id: None }).unwrap();
        let mut world = world;
        world.headers.insert("authorization", format!("Bearer {}", token.expose_for_child_environment()).parse().unwrap());
        world
    }

    fn seed(&self) {
        let node = || Actor::Agent { agent_id: "node".into() };
        for (actor, id, command) in [
            (Actor::System, "agent", Command::RegisterAgent { agent_id: "node".into(), name: "Node".into(), at: 0 }),
            (Actor::User { user_id: "user".into() }, "request", Command::CreateRequest {
                request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false }),
            (Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask {
                priority: Default::default(), plan_items: None, continues: None, task_id: "task".into(), request_id: "request".into(),
                title: "Work".into(), agent_id: Some("node".into()), review_prs: false, dependencies: Default::default(), stack: None,
                launch: Some(LaunchPlan::new("node", "/tmp")) }),
            (node(), "start", Command::StartTask { task_id: "task".into() }),
            (node(), "pr", Command::RegisterPr {
                task_id: "task".into(), pr_id: "pr-1".into(), host: "github.com".into(), repository: "ana/app".into(), number: 1,
                head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }),
        ] {
            let state = self.daemon.domain().state();
            self.daemon.domain().execute(&actor, &CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(),
                expected_revision: state.revision, command,
            }, None, || Ok(())).unwrap();
        }
    }

    /// A file of Alondra's files folder, attached the way the node's MCP call attaches it.
    fn attach(&self, name: &str, content: &[u8]) -> AttachmentRef {
        let stored = self.home.join("files").join(name);
        std::fs::write(&stored, content).unwrap();
        alondra_engine_ports::stored_files::attachment_ref(&self.home, name.into(), name.into(), &stored).unwrap()
    }

    /// A worktree of the task, as the daemon records it.
    fn worktree(&self) -> crate::test_support::Directory {
        let worktree = crate::test_support::Directory::new();
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        let state = self.daemon.domain().state();
        self.daemon.domain().execute(&Actor::System, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "worktree".into(),
            expected_revision: state.revision,
            command: Command::RecordTaskWorktree {
                task_id: "task".into(), path: worktree.to_string_lossy().into_owned(), origin: WorktreeOrigin::Task, branch: None,
            },
        }, None, || Ok(())).unwrap();
        worktree
    }

    fn pngs(&self, names: &[String]) -> Vec<AttachmentRef> {
        names.iter().map(|name| self.attach(name, PNG)).collect()
    }

    fn delivery(id: &str, attachments: Vec<AttachmentRef>) -> Command {
        Command::PresentResult {
            task_id: "task".into(), interaction_id: id.into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            attachments, checklist: vec![], card: CardSpec { summary: Some(Box::new(crate::engine_tests::plain_summary("The work is ready"))), ..CardSpec::delivery("Review changes", &[], true) },
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr-1".into(), head: HEAD.into() }],
        }
    }

    /// Alondra already knows what GitHub reports of the pull request, so a delivery arrives once.
    async fn pull_request_known(&self) {
        self.daemon.client().catch_up_task(&"node".into(), &Self::delivery("not-sent", vec![])).await.unwrap();
    }

    /// The delivery as a node sends it; when the daemon's own reads of the pull request moved the
    /// revision meanwhile, it answers `stale_revision` and the node sends the same command again.
    async fn deliver(&self, id: &str, attachments: Vec<AttachmentRef>) -> Reply {
        let command = Self::delivery(id, attachments);
        let mut revision = self.daemon.domain().state().revision;
        loop {
            let envelope = CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: self.daemon.domain().state().data_epoch.clone(),
                command_id: format!("deliver-{id}-{revision}").into(), expected_revision: revision, command: command.clone(),
            };
            let reply = execute_command(self.daemon.clone(), "127.0.0.1:12345".parse().unwrap(), None, self.headers.clone(), envelope).await;
            let status = reply.status();
            let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            match body["current_revision"].as_u64().filter(|current| body["code"] == "stale_revision" && *current != revision) {
                Some(current) => revision = current,
                None => return Reply { status, body },
            }
        }
    }

    /// The interactions the delivery stored.
    fn cards(&self) -> usize {
        self.daemon.domain().state().interactions.len()
    }

    fn stored_attachments(&self, id: &str) -> Vec<String> {
        self.daemon.domain().state().interactions[&InteractionId::from(id)].attachments.iter().map(|attachment| attachment.name.clone()).collect()
    }
}

impl Reply {
    fn refused(&self, message: &str) {
        assert_ne!(self.status, StatusCode::OK, "{}", self.body);
        assert!(self.body.to_string().contains(&message.replace('"', "\\\"")), "{message} is not in {}", self.body);
    }
}

const JPEG: &[u8] = b"\xff\xd8\xff\xe0000000";
/// A folder of a worktree the fake git does not list as uncommitted, as a node's ignored scratch folder.
const IGNORED: &str = ".claude";

/// A file of `folder`'s own `files` folder, attached by its path there, as a node attaches a capture
/// of its worktree before Alondra copies it.
fn attached_from(folder: &Path, name: &str, content: &[u8]) -> AttachmentRef {
    let stored = folder.join("files").join(name);
    std::fs::create_dir_all(folder.join("files")).unwrap();
    std::fs::write(&stored, content).unwrap();
    let mut attachment = alondra_engine_ports::stored_files::attachment_ref(folder, name.into(), name.into(), &stored).unwrap();
    attachment.content_reference = stored.to_string_lossy().into_owned();
    attachment
}

fn upload(name: &str, number: usize) -> String {
    format!("![{name}](https://github.com/user-attachments/assets/8733a0a1-a6c6-4bec-8c78-c7097ea7598{:x})\n", number % 16)
}

fn names(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("shot-{n:03}.png")).collect()
}

fn uploads(names: &[String]) -> String {
    names.iter().enumerate().map(|(n, name)| upload(name, n)).collect()
}

// spec: delivery-captures/gate/uploads-attached [unit]
#[tokio::test]
async fn a_delivery_attaching_the_39_uploaded_images_is_stored_with_them_in_the_descriptions_order() {
    let shots = names(39);
    let world = World::new(Some(&uploads(&shots)));
    let mut attached = world.pngs(&shots);
    attached.reverse();
    let reply = world.deliver("delivery", attached).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(world.stored_attachments("delivery"), shots);
}

// spec: delivery-captures/gate/upload-not-attached [unit]
#[tokio::test]
async fn an_uploaded_image_the_delivery_does_not_attach_refuses_it_and_stores_no_card() {
    let world = World::new(Some(&upload("home-en-dark.png", 1)));
    let before = world.cards();
    let reply = world.deliver("delivery", vec![]).await;
    reply.refused("The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result.");
    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/upload-without-name [unit]
#[tokio::test]
async fn an_upload_with_an_empty_alt_text_is_refused_on_arrival_with_its_position() {
    let body = format!("{}{}{}", upload("a.png", 1), upload("b.png", 2), upload("", 3));
    let world = World::new(Some(&body));
    let before = world.cards();
    let attached = world.pngs(&["a.png".into(), "b.png".into()]);
    world.deliver("delivery", attached).await
        .refused("Image 3 of the pull request has no file name: write the file's name as its alt text.");
    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/repository-file-refused [unit]
#[tokio::test]
async fn a_capture_linked_from_the_repository_is_refused_on_arrival_whichever_the_link() {
    for link in [
        "docs/captures/a.png",
        "https://github.com/ana/app/raw/feature/docs/captures/a.png",
        "https://github.com/ana/app/raw/8733a0a1a6c6abebd78c7097ea7598920ce2542d/docs/captures/a.png",
        "https://github.com/ana/app/blob/feature/docs/captures/a.png?raw=true",
        "https://raw.githubusercontent.com/ana/app/feature/docs/captures/a.png",
    ] {
        let world = World::new(Some(&format!("![a]({link})")));
        let before = world.cards();
        world.deliver("delivery", vec![]).await.refused(
            "Captures do not go in the repository: docs/captures/a.png is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit.");
        assert_eq!(world.cards(), before, "{link}");
    }
}

// spec: delivery-captures/gate/spec-evidence-allowed [unit]
#[tokio::test]
async fn the_evidence_a_spec_of_the_task_keeps_may_stay_in_the_repository() {
    let feature = "@spec:billing.captures\nFeature: Refunds\n\n  @id:refund @judged:capture @evidence:specs/billing/captures/*.png\n  Scenario: The sheet shows the refund\n    Then it shows 20 EUR\n";
    let world = World::new(Some("![refund](specs/billing/captures/refund-en.png)"));
    let before = world.cards();
    world.deliver("refused", vec![]).await.refused("Captures do not go in the repository");
    assert_eq!(world.cards(), before, "without the spec the file of the repository is refused");
    let tree = Tree(BTreeMap::from([("specs/billing/refund.feature".to_owned(), feature.as_bytes().to_vec())]));
    assert_eq!(crate::delivery_captures::evidence(&*world.daemon.domain(), &world.daemon.domain().state(), &"task".into()), Vec::<String>::new());
    world.daemon.domain().ports().provide::<dyn SpecWorktrees>(Arc::new(Worktree(tree)));
    assert_eq!(crate::delivery_captures::evidence(&*world.daemon.domain(), &world.daemon.domain().state(), &"task".into()), ["specs/billing/captures/*.png"]);
    let reply = world.deliver("accepted", vec![]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

// spec: delivery-captures/gate/spec-evidence-allowed [unit]
#[tokio::test]
async fn the_evidence_a_spec_probata_reads_keeps_may_stay_in_the_repository() {
    let settings = "format = 1\n\n[specs]\nengine = \"probata\"\nenabled = true\n";
    let feature = "@spec:billing.captures\nFeature: Refunds\n\n  @id:refund @look\n  Scenario: The sheet shows the refund\n    Evidence: specs/billing/captures/*.png\n    Criteria: it shows 20 EUR\n    Given a refund\n    When the sheet is drawn\n    Then it shows 20 EUR\n";
    let world = World::new(Some("![refund](specs/billing/captures/refund-en.png)"));
    let before = world.cards();
    world.deliver("refused", vec![]).await.refused("Captures do not go in the repository");
    assert_eq!(world.cards(), before, "without the spec the file of the repository is refused");
    let tree = Tree(BTreeMap::from([
        ("alondra.toml".to_owned(), settings.as_bytes().to_vec()),
        ("specs/billing/refund.feature".to_owned(), feature.as_bytes().to_vec()),
    ]));
    world.daemon.domain().ports().provide::<dyn SpecWorktrees>(Arc::new(Worktree(tree)));
    assert_eq!(crate::delivery_captures::evidence(&*world.daemon.domain(), &world.daemon.domain().state(), &"task".into()), ["specs/billing/captures/*.png"]);
    let reply = world.deliver("accepted", vec![]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

// spec: delivery-captures/gate/other-images-ignored [unit]
#[tokio::test]
async fn a_badge_is_accepted_on_arrival_and_the_card_holds_no_capture() {
    let world = World::new(Some("![build](https://img.shields.io/badge/build-passing-green.svg)"));
    let reply = world.deliver("delivery", vec![]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(world.stored_attachments("delivery").is_empty());
}

// spec: delivery-captures/gate/not-an-image [unit]
#[tokio::test]
async fn an_attached_capture_whose_content_is_text_is_refused_on_arrival() {
    let world = World::new(Some(&upload("home.png", 1)));
    let before = world.cards();
    let text = world.attach("home.png", b"not an image at all");
    world.deliver("delivery", vec![text]).await.refused("home.png is not a PNG or JPEG image: upload and attach it as one of those.");
    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/a-capture-attached-from-the-task-s-worktree [unit]
#[tokio::test]
async fn a_jpeg_attached_from_the_tasks_worktree_is_accepted_and_the_card_keeps_alondras_copy() {
    let world = World::new(Some(&upload("home.jpg", 1)));
    let worktree = world.worktree();
    let reply = world.deliver("delivery", vec![attached_from(&worktree.join(IGNORED), "home.jpg", JPEG)]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let state = world.daemon.domain().state();
    let kept = &state.interactions[&InteractionId::from("delivery")].attachments;
    assert_eq!(world.stored_attachments("delivery"), ["home.jpg"]);
    assert_eq!(std::fs::read(world.home.join(&kept[0].content_reference)).unwrap(), JPEG);
    assert!(kept[0].content_reference.starts_with("files/"), "{}", kept[0].content_reference);
}

// spec: delivery-captures/gate/an-attached-capture-that-cannot-be-read [unit]
#[tokio::test]
async fn a_capture_that_cannot_be_read_is_refused_with_why() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = World::new(Some(&upload("home.jpg", 1)));
    let worktree = world.worktree();
    let elsewhere = crate::test_support::Directory::new();
    let before = world.cards();

    let gone = attached_from(&worktree.join(IGNORED), "home.jpg", JPEG);
    std::fs::remove_file(&gone.content_reference).unwrap();
    world.deliver("gone", vec![gone]).await
        .refused("home.jpg cannot be read: the attached file no longer exists. Attach a file that exists.");

    let outside = attached_from(&elsewhere, "home.jpg", JPEG);
    world.deliver("outside", vec![outside]).await
        .refused("home.jpg cannot be read: the attached file is outside Alondra's files folder and the task's worktrees. Copy it into your worktree and attach that copy.");

    let closed = attached_from(&worktree.join(IGNORED), "home.jpg", JPEG);
    std::fs::set_permissions(&closed.content_reference, std::fs::Permissions::from_mode(0o000)).unwrap();
    world.deliver("closed", vec![closed]).await
        .refused("home.jpg cannot be read: Alondra has no permission to open the attached file. Give it read permission and deliver again.");

    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/too-large [unit]
#[tokio::test]
async fn a_capture_of_ten_megabytes_and_a_byte_is_refused_on_arrival_by_the_captures_gate() {
    let world = World::new(Some(&upload("home.png", 1)));
    let before = world.cards();
    let mut big = world.attach("home.png", PNG);
    big.bytes = 10 * 1024 * 1024 + 1;
    world.deliver("delivery", vec![big]).await.refused("home.png is larger than 10 MB: upload and attach a smaller file.");
    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/at-most-100 [unit]
#[tokio::test]
async fn a_hundred_captures_arrive_and_a_hundred_and_one_are_refused() {
    let accepted = World::new(Some(&uploads(&names(100))));
    let attached = accepted.pngs(&names(100));
    let reply = accepted.deliver("delivery", attached).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(accepted.stored_attachments("delivery").len(), 100);
    let refused = World::new(Some(&uploads(&names(101))));
    let before = refused.cards();
    let attached = refused.pngs(&names(101));
    refused.deliver("delivery", attached).await.refused("The delivery has 101 captures; at most 100: remove some from the pull request and from the final result.");
    assert_eq!(refused.cards(), before);
}

// spec: delivery-captures/gate/provider-without-uploads [unit]
#[tokio::test]
async fn names_without_images_make_the_card_hold_the_files_in_the_attached_order() {
    let world = World::new(Some("Seen in Alondra: home-en-light.png, home-es-dark.png"));
    let attached = vec![world.attach("home-es-dark.png", PNG), world.attach("home-en-light.png", PNG)];
    let reply = world.deliver("delivery", attached).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(world.stored_attachments("delivery"), ["home-es-dark.png", "home-en-light.png"]);
}

// spec: delivery-captures/gate/description-unreadable [unit]
#[tokio::test]
async fn a_provider_that_does_not_answer_refuses_the_delivery_on_arrival_and_stores_no_card() {
    let world = World::new(None);
    let before = world.cards();
    world.deliver("delivery", vec![]).await.refused("The pull request's description could not be read: deliver again in a moment.");
    assert_eq!(world.cards(), before);
}

// spec: delivery-captures/gate/every-problem-at-once [unit]
#[tokio::test]
async fn a_delivery_with_several_problems_is_refused_once_with_all_of_them_and_stores_no_card() {
    let body = format!("{}{}![a](docs/captures/a.png)\n{}", upload("home-en-dark.png", 1), upload("", 2), upload("notes.png", 3));
    let world = World::new(Some(&body));
    let before = world.cards();
    let notes = world.attach("notes.png", b"not an image at all");
    let reply = world.deliver("delivery", vec![notes]).await;
    let problems = [
        "The pull request shows home-en-dark.png but the delivery does not attach it: attach the same file to the final result.",
        "Image 2 of the pull request has no file name: write the file's name as its alt text.",
        "Captures do not go in the repository: docs/captures/a.png is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit.",
        "notes.png is not a PNG or JPEG image: upload and attach it as one of those.",
    ];
    assert_ne!(reply.status, StatusCode::OK, "{}", reply.body);
    let refusal: Vec<&str> = reply.body["message"].as_str().unwrap().lines().collect();
    assert_eq!(refusal, problems);
    assert_eq!(world.cards(), before);
}

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
#[tokio::test]
async fn a_description_githubs_limit_holds_back_makes_the_task_wait_for_github() {
    let world = World::new(None);
    world.pull_request_known().await;
    world.view.limit(alondra_engine_ports::github_limit::RateLimit {
        resumes: Some(alondra_core::clock::now_millis() + 107_000),
        ..alondra_engine_ports::github_limit::RateLimit::primary("API rate limit already exceeded for user ID 1.")
    });
    let reply = world.deliver("delivery", vec![]).await;
    assert_eq!(reply.body["code"], "github_unreachable", "{}", reply.body);
    reply.refused("end your turn, and Alondra tells you when GitHub answers");
    let state = world.daemon.domain().state();
    assert_eq!(state.tasks[&"task".into()].github_wait.as_ref().map(|wait| wait.delivery.0.as_str()), Some("delivery"));
}

// spec: delivery-captures/gate/reads-once [unit]
#[tokio::test]
async fn the_description_is_read_once_and_drawing_the_card_asks_the_provider_for_nothing() {
    use alondra_views::{Client, RenderContext, Transport, build, live::LiveSnapshot, text::Lang};
    let shots = names(39);
    let world = World::new(Some(&uploads(&shots)));
    world.pull_request_known().await;
    let attached = world.pngs(&shots);
    let reply = world.deliver("delivery", attached).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let read = world.daemon.domain().read();
    let live = LiveSnapshot::default();
    for _ in 0..10 {
        build("card:delivery", RenderContext {
            domain: read.state(), index: read.index(), live: &live, client: Client::Tui, lang: Lang::En,
            transport: Transport::Loopback, cursor: "test", rendered_at: "",
        }).unwrap();
    }
    assert_eq!(*world.provider.reads.lock().unwrap(), 1);
    assert_eq!(*world.provider.image_fetches.lock().unwrap(), 0);
}
