// implements: model-catalog
use super::*;
use alondra_core::accounts::Provider;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use std::sync::atomic::AtomicUsize;
use tokio::sync::{Notify, Semaphore};

const LIST: &str = r#"{"gpt-6.1-sol":{"litellm_provider":"openai","mode":"responses","input_cost_per_token":0.000002,"output_cost_per_token":0.00001}}"#;

fn catalog(revision: u64, more: &str) -> Vec<u8> {
    format!("format = 1\nrevision = {revision}\n\n[[model]]\nid = \"claude/claude-nova-9\"\nname = \"Nova Nine\"\n{more}").into_bytes()
}

const NOVA: &str = "[[model]]\nid = \"codex/gpt-9-nv\"\nname = \"GPT-9 Nova\"\nprice = { input = 2, output = 10 }\n";

#[derive(Clone)]
struct Answer {
    status: u16,
    body: Vec<u8>,
    etag: Option<&'static str>,
}

fn ok(body: impl Into<Vec<u8>>) -> Answer {
    Answer { status: 200, body: body.into(), etag: None }
}

struct Seen {
    method: String,
    uri: String,
    headers: HeaderMap,
    body: usize,
}

#[derive(Default)]
struct Served {
    answers: Mutex<BTreeMap<String, Answer>>,
    seen: Mutex<Vec<Seen>>,
    held: Mutex<Option<Arc<Semaphore>>>,
    arrived: Notify,
}

impl Served {
    fn answer(&self, path: &str, answer: Answer) {
        self.answers.lock().unwrap().insert(path.to_owned(), answer);
    }

    fn requests(&self, path: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|seen| seen.uri == path).count()
    }

    fn last_header(&self, path: &str, name: &str) -> Option<String> {
        self.seen.lock().unwrap().iter().rev().find(|seen| seen.uri == path)
            .and_then(|seen| seen.headers.get(name)).map(|value| value.to_str().unwrap().to_owned())
    }
}

async fn serve(State(served): State<Arc<Served>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 1024).await.unwrap().len();
    let path = parts.uri.to_string();
    let known = parts.headers.get("if-none-match").and_then(|value| value.to_str().ok()).map(str::to_owned);
    served.seen.lock().unwrap().push(Seen { method: parts.method.to_string(), uri: path.clone(), headers: parts.headers, body });
    served.arrived.notify_one();
    let held = served.held.lock().unwrap().clone();
    if let Some(held) = held {
        held.acquire().await.unwrap().forget();
    }
    let Some(answer) = served.answers.lock().unwrap().get(&path).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    if answer.etag.is_some() && answer.etag == known.as_deref() {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    let mut response = (StatusCode::from_u16(answer.status).unwrap(), answer.body).into_response();
    if let Some(etag) = answer.etag {
        response.headers_mut().insert("etag", etag.parse().unwrap());
    }
    response
}

struct Fixture {
    home: tempfile::TempDir,
    served: Arc<Served>,
    address: String,
    changes: Arc<AtomicUsize>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Fixture {
    async fn new() -> Self {
        let served = Arc::new(Served::default());
        served.answer("/catalog", ok(catalog(7, "")));
        served.answer("/prices", ok(LIST));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new().fallback(serve).with_state(served.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { home: tempfile::tempdir().unwrap(), served, address, changes: Default::default(), server }
    }

    fn open_at(&self, address: &str, models: &[(Provider, &str)]) -> Arc<ModelData> {
        let models: BTreeSet<(Provider, String)> = models.iter().map(|(provider, model)| (*provider, (*model).to_owned())).collect();
        let changes = self.changes.clone();
        ModelData::open(
            self.home.path().to_owned(), format!("{address}/catalog"), format!("{address}/prices"),
            Box::new(move || models.clone()), Box::new(move || { changes.fetch_add(1, Ordering::SeqCst); }),
        )
    }

    fn open(&self) -> Arc<ModelData> {
        self.open_at(&self.address, &[(Provider::Codex, "gpt-6.1-sol")])
    }

    fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
        std::fs::write(self.home.path().join(file), bytes).unwrap();
    }

    fn read(&self, file: &str) -> Vec<u8> {
        std::fs::read(self.home.path().join(file)).unwrap()
    }
}

/// An address nothing listens on.
fn unreachable_address() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

fn now() -> i64 {
    alondra_core::now_millis()
}

const HOUR: i64 = 3_600_000;

fn input_price(data: &ModelData) -> Option<f64> {
    data.price_of(Provider::Codex, "gpt-6.1-sol").map(|(price, _)| price.input)
}

// spec: model-catalog/catalog/new-model-without-a-release [unit]
#[tokio::test]
async fn a_published_model_gets_its_name_and_price_while_the_daemon_keeps_running() {
    let fixture = Fixture::new().await;
    let data = fixture.open_at(&fixture.address, &[(Provider::Codex, "gpt-9-nv")]);
    data.check(now(), true).await;
    let before = data.snapshot().rows;
    assert_eq!((before[0].name.as_str(), before[0].price), ("GPT-9 Nv", None));
    let changed = fixture.changes.load(Ordering::SeqCst);

    fixture.served.answer("/catalog", ok(catalog(8, NOVA)));
    data.check(now(), false).await;

    let after = data.snapshot();
    assert_eq!((after.rows[0].name.as_str(), after.rows[0].price), ("GPT-9 Nova", Some((2.0, 10.0, PriceSource::Corrected))));
    assert!(fixture.changes.load(Ordering::SeqCst) > changed, "what ended with no price is priced again");
    assert_eq!(after.changes[0].change, ModelChange::New { name: "GPT-9 Nova".into(), input: 2.0, output: 10.0 });
}

#[tokio::test]
async fn the_list_names_models_from_its_own_catalog_whatever_the_process_uses() {
    let models = [(Provider::Codex, "gpt-9-nv")];
    let (fixture, other) = (Fixture::new().await, Fixture::new().await);
    let data = fixture.open_at(&fixture.address, &models);
    other.served.answer("/catalog", ok(catalog(8, NOVA)));
    let newer = other.open_at(&other.address, &models);
    newer.check(now(), true).await;
    assert_eq!(newer.snapshot().rows[0].name, "GPT-9 Nova");
    assert_eq!(data.snapshot().rows[0].name, "GPT-9 Nv");
}

// spec: model-catalog/catalog/unchanged-sends-nothing [unit]
#[tokio::test]
async fn an_unchanged_catalog_is_not_downloaded_again() {
    let fixture = Fixture::new().await;
    fixture.served.answer("/catalog", Answer { status: 200, body: catalog(7, ""), etag: Some("\"abc\"") });
    let data = fixture.open();
    data.check(now() - HOUR, false).await;
    let kept = data.catalog();
    data.check(now(), false).await;
    assert_eq!(fixture.served.last_header("/catalog", "if-none-match").as_deref(), Some("\"abc\""));
    assert!(Arc::ptr_eq(&kept, &data.catalog()));
    let snapshot = data.snapshot();
    assert_eq!((snapshot.outcome, snapshot.checked_minutes_ago), (Some(CheckOutcome::UpToDate), Some(0)));
}

// spec: model-catalog/catalog/last-good-copy-stays [unit]
#[tokio::test]
async fn what_cannot_be_used_changes_nothing() {
    let fixture = Fixture::new().await;
    fixture.write(CATALOG_FILE, catalog(7, ""));
    let whole = catalog(8, NOVA);
    let cases = [
        (Answer { status: 500, body: vec![], etag: None }, CheckOutcome::Server(500)),
        (ok(&whole[..whole.len() - 4]), CheckOutcome::Unreadable),
        (ok(vec![b'#'; model_catalog::MAX_BYTES + 1]), CheckOutcome::TooLarge),
        (ok(catalog(6, "")), CheckOutcome::Older),
        (ok(b"format = 2\nrevision = 9\n".to_vec()), CheckOutcome::NeedsNewer),
    ];
    let offline = fixture.open_at(&unreachable_address(), &[]);
    offline.check(now(), false).await;
    assert_eq!((offline.snapshot().outcome, offline.catalog().revision), (Some(CheckOutcome::NoConnection), 7));
    for (answer, said) in cases {
        fixture.served.answer("/catalog", answer);
        let data = fixture.open();
        data.check(now(), false).await;
        assert_eq!(data.snapshot().outcome, Some(said));
        assert_eq!(data.catalog().revision, 7, "{said:?}");
        assert_eq!(fixture.read(CATALOG_FILE), catalog(7, ""), "{said:?}");
    }
}

// spec: model-catalog/catalog/first-start-without-network [unit]
#[tokio::test]
async fn there_is_a_catalog_before_the_first_download() {
    let fixture = Fixture::new().await;
    let data = fixture.open_at(&unreachable_address(), &[]);
    assert_eq!(*data.catalog(), model_catalog::shipped());
    data.check(now(), false).await;
    assert_eq!(*data.catalog(), model_catalog::shipped());
    assert!(!fixture.home.path().join(CATALOG_FILE).exists());
}

// spec: model-catalog/catalog/newer-of-saved-and-shipped [unit]
#[tokio::test]
async fn the_newer_of_the_saved_and_the_shipped_catalog_is_used() {
    let fixture = Fixture::new().await;
    for (saved, shipped, used) in [(9, 7, 9), (7, 9, 9)] {
        fixture.write(CATALOG_FILE, catalog(saved, ""));
        let shipped = model_catalog::parse(&catalog(shipped, "")).unwrap();
        assert_eq!(catalog_at_start(fixture.home.path(), shipped).0.revision, used);
    }
}

// spec: model-catalog/catalog/unreadable-saved-copy [unit]
#[tokio::test]
async fn a_saved_copy_that_cannot_be_read_is_set_aside() {
    let fixture = Fixture::new().await;
    let whole = catalog(9, NOVA);
    fixture.write(CATALOG_FILE, &whole[..whole.len() - 4]);
    let data = fixture.open();
    assert_eq!(*data.catalog(), model_catalog::shipped());
    data.check(now(), false).await;
    assert_eq!(fixture.read(CATALOG_FILE), catalog(7, ""));
}

// spec: model-catalog/catalog/cut-while-saving [unit]
#[tokio::test]
async fn a_daemon_stopped_while_it_saves_keeps_a_whole_catalog() {
    let fixture = Fixture::new().await;
    fixture.write(CATALOG_FILE, catalog(7, ""));
    let next = catalog(8, NOVA);
    fixture.write("model-catalog.tmp", &next[..next.len() / 2]);
    fixture.served.answer("/catalog", ok(next.clone()));
    let data = fixture.open();
    assert_eq!(data.catalog().revision, 7);
    data.check(now(), false).await;
    assert_eq!((data.catalog().revision, fixture.read(CATALOG_FILE)), (8, next));
}

// spec: model-catalog/catalog/one-check-at-a-time [unit]
#[tokio::test]
async fn asking_twice_makes_one_check() {
    let fixture = Fixture::new().await;
    let release = Arc::new(Semaphore::new(0));
    *fixture.served.held.lock().unwrap() = Some(release.clone());
    let data = fixture.open();
    let ask = |asked| {
        let data = data.clone();
        tokio::spawn(async move { if asked { data.check(now(), true).await } else { data.check_automatically(now()).await } })
    };
    let first = ask(true);
    fixture.served.arrived.notified().await;
    assert!(data.snapshot().checking);
    let others = [ask(true), ask(false)];
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    release.add_permits(8);
    first.await.unwrap();
    for other in others {
        other.await.unwrap();
    }
    assert_eq!(fixture.served.requests("/catalog"), 1);
    let snapshot = data.snapshot();
    assert_eq!((snapshot.checking, snapshot.outcome), (false, Some(CheckOutcome::Updated)));
}

// spec: model-catalog/catalog/switched-off [unit]
#[tokio::test]
async fn with_the_switch_off_nothing_is_asked_for_on_its_own() {
    let fixture = Fixture::new().await;
    fixture.write(CATALOG_FILE, catalog(7, ""));
    let data = fixture.open();
    data.set_automatic(false).unwrap();
    for hours in [0, 6, 24, 48] {
        data.check_automatically(now() + hours * HOUR).await;
    }
    assert_eq!((fixture.served.requests("/catalog"), fixture.served.requests("/prices"), data.catalog().revision), (0, 0, 7));
    data.check(now(), true).await;
    assert_eq!((fixture.served.requests("/catalog"), fixture.served.requests("/prices")), (1, 1));
}

// spec: model-catalog/catalog/asks-without-personal-data [unit]
#[tokio::test]
async fn the_requests_say_nothing_of_the_user() {
    let fixture = Fixture::new().await;
    fixture.served.answer("/catalog", Answer { status: 200, body: catalog(7, ""), etag: Some("\"c\"") });
    fixture.served.answer("/prices", Answer { status: 200, body: LIST.into(), etag: Some("\"p\"") });
    let data = fixture.open();
    data.check(now(), true).await;
    data.check(now(), true).await;
    let seen = fixture.served.seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    for request in seen.iter() {
        assert_eq!((request.method.as_str(), request.body), ("GET", 0));
        assert!(["/catalog", "/prices"].contains(&request.uri.as_str()), "{}", request.uri);
        let mut names: Vec<&str> = request.headers.keys().map(|name| name.as_str())
            .filter(|name| !["host", "accept-encoding"].contains(name)).collect();
        names.sort_unstable();
        names.retain(|name| *name != "if-none-match");
        assert_eq!(names, ["accept", "user-agent"]);
        assert_eq!(request.headers["user-agent"], concat!("alondrad/", env!("CARGO_PKG_VERSION")));
    }
    assert!(seen[2].headers.contains_key("if-none-match") && seen[3].headers.contains_key("if-none-match"));
}

// spec: model-catalog/prices/once-a-day [unit]
#[tokio::test]
async fn the_public_list_is_asked_for_once_a_day_at_most_on_its_own() {
    let fixture = Fixture::new().await;
    fixture.served.answer("/prices", Answer { status: 200, body: LIST.into(), etag: Some("\"p\"") });
    let data = fixture.open();
    let start = now();
    for hours in [0, 6, 12, 18] {
        data.check_automatically(start + hours * HOUR).await;
    }
    assert_eq!((fixture.served.requests("/prices"), fixture.served.requests("/catalog")), (1, 4));
    data.check_automatically(start + 24 * HOUR).await;
    assert_eq!(fixture.served.requests("/prices"), 2);
    assert_eq!(fixture.served.last_header("/prices", "if-none-match").as_deref(), Some("\"p\""));
}

// spec: model-catalog/prices/unusable-list-keeps-the-last [unit]
#[tokio::test]
async fn a_list_that_cannot_be_used_leaves_the_last_good_one() {
    let fixture = Fixture::new().await;
    let data = fixture.open();
    data.check(now(), true).await;
    let saved = fixture.read(PRICES_FILE);
    let offline = fixture.open_at(&unreachable_address(), &[]);
    offline.check(now(), true).await;
    assert_eq!((input_price(&offline), fixture.read(PRICES_FILE)), (Some(2.0), saved.clone()));
    let cases = [
        ok("<html>"),
        ok(vec![b' '; model_prices::MAX_LIST_BYTES + 1]),
        ok(r#"{"mistral-large":{"litellm_provider":"mistral","mode":"chat","input_cost_per_token":0.000002,"output_cost_per_token":0.000006}}"#),
    ];
    for answer in cases {
        fixture.served.answer("/prices", answer);
        data.check(now(), true).await;
        assert_eq!(data.snapshot().outcome, Some(CheckOutcome::PricesUnusable));
        assert_eq!((input_price(&data), fixture.read(PRICES_FILE)), (Some(2.0), saved.clone()));
    }
}

// spec: model-catalog/prices/your-price-in-a-file [unit]
#[tokio::test]
async fn the_users_price_is_read_from_its_file_without_a_restart() {
    let fixture = Fixture::new().await;
    let data = fixture.open();
    data.check(now(), true).await;
    assert_eq!(input_price(&data), Some(2.0));
    let written = "[prices.\"codex/gpt-6.1-sol\"]\ninput = 1.5\noutput = 8\n";
    fixture.write(model_prices::USER_FILE, written);
    let yours = |data: &ModelData| data.price_of(Provider::Codex, "gpt-6.1-sol").map(|(price, source)| (price.input, price.output, source));
    assert_eq!(yours(&data), Some((1.5, 8.0, PriceSource::Yours)));
    fixture.served.answer("/catalog", ok(catalog(8, "[[model]]\nid = \"codex/gpt-6.1-sol\"\nprice = { input = 3, output = 12 }\n")));
    data.check(now(), true).await;
    assert_eq!(yours(&data), Some((1.5, 8.0, PriceSource::Yours)));
    assert_eq!(fixture.read(model_prices::USER_FILE), written.as_bytes());
}

// spec: model-catalog/prices/priced-from-memory [unit]
#[tokio::test]
async fn showing_costs_reads_no_file_and_asks_for_nothing() {
    let fixture = Fixture::new().await;
    fixture.open().check(now(), true).await;
    let data = fixture.open();
    std::fs::remove_file(fixture.home.path().join(CATALOG_FILE)).unwrap();
    std::fs::remove_file(fixture.home.path().join(PRICES_FILE)).unwrap();
    let asked = fixture.served.seen.lock().unwrap().len();
    for _ in 0..10 {
        assert_eq!(input_price(&data), Some(2.0));
        assert_eq!(data.snapshot().rows[0].price, Some((2.0, 10.0, PriceSource::Litellm)));
    }
    assert_eq!(fixture.served.seen.lock().unwrap().len(), asked);
}

// spec: settings-screen/models-and-prices/switch [unit]
#[tokio::test]
async fn the_switch_is_kept_and_leaves_the_users_prices_alone() {
    let fixture = Fixture::new().await;
    assert!(fixture.open().automatic());
    let written = "# mine\n[prices.\"codex/gpt-6.1-sol\"]\ninput = 1.5\noutput = 8\n";
    fixture.write(model_prices::USER_FILE, written);
    fixture.open().set_automatic(false).unwrap();
    let restarted = fixture.open();
    assert!(!restarted.automatic());
    let kept = String::from_utf8(fixture.read(model_prices::USER_FILE)).unwrap();
    assert!(kept.contains("# mine") && kept.contains("input = 1.5") && kept.contains("output = 8"), "{kept}");
    assert_eq!(input_price(&restarted), Some(1.5));
}

// spec: settings-screen/models-and-prices/changes-are-bounded [unit]
#[tokio::test]
async fn only_the_last_changes_are_kept() {
    let fixture = Fixture::new().await;
    let data = fixture.open_at(&fixture.address, &[(Provider::Codex, "gpt-9-nv")]);
    for revision in 1..=25u32 {
        let price = format!("[[model]]\nid = \"codex/gpt-9-nv\"\nprice = {{ input = {revision}, output = 10 }}\n");
        fixture.served.answer("/catalog", ok(catalog(u64::from(revision) + 1, &price)));
        data.check(now(), false).await;
    }
    let changes = data.snapshot().changes;
    assert_eq!(changes.len(), CHANGES_KEPT);
    assert!(matches!(changes[0].change, ModelChange::Price { to: [25.0, 10.0], .. }), "{:?}", changes[0]);
}

// spec: settings-screen/models-and-prices/which-models [unit]
#[tokio::test]
async fn the_list_has_the_models_offered_and_used() {
    let fixture = Fixture::new().await;
    let offered: AccountModelCatalog = serde_json::from_value(serde_json::json!({
        "account": { "provider": "claude", "account": "default" }, "revision": "1", "measured_at": 0,
        "models": [{ "model": "claude-opus-5-6", "display_name": "Opus" }, { "model": "opus", "display_name": "Opus" }],
    })).unwrap();
    let models = relevant_models([(Provider::Codex, "gpt-6.1-sol".to_owned())].into(), [&offered]);
    let models: Vec<(Provider, &str)> = models.iter().map(|(provider, model)| (*provider, model.as_str())).collect();
    fixture.served.answer("/prices", ok(LIST.replace("gpt-6.1-sol", "gpt-6-luna")));
    let data = fixture.open_at(&fixture.address, &models);
    data.check(now(), true).await;
    let mut names: Vec<String> = data.snapshot().rows.into_iter().map(|row| row.name).collect();
    names.sort();
    assert_eq!(names, ["GPT-6.1 Sol", "Opus 5.6"]);
}
