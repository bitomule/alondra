use super::*;
use crate::DomainStore;
use crate::testing::Fixture;
use crate::finished_history::{Card, FinishedHistory, HOUR, START, known_word};
use alondra_engine_ports::finished_work::DEFAULT_RESULTS;
use alondra_engine_ports::finished_work::{Reader, Use, Uses};
use serde_json::json;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;

struct World {
    fixture: Fixture,
    history: FinishedHistory,
    work: StoredFinishedWork,
}

impl World {
    fn new() -> Self {
        let fixture = Fixture::new();
        drop(DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap());
        let history = FinishedHistory::on(&fixture.path());
        let work = StoredFinishedWork::of(&history.connection).unwrap();
        Self { fixture, history, work }
    }

    /// The done task "task" of the closed request "request".
    fn with_task() -> Self {
        let world = Self::new();
        world.history.request("request", "The request", "Do it", Some("shop"));
        world.history.task("task", "request", "The task", "done", Some("shop"), START + HOUR);
        world
    }

    fn store(&self) -> DomainStore {
        DomainStore::open(&self.fixture.path(), &alondra_domain_rules::Rules).unwrap()
    }

    fn page(&self, words: &str, offset: usize, limit: usize) -> Result<Found, DomainError> {
        self.work.search(&Search { words: words.into(), reach: Reach::Everything, offset, limit })
    }

    fn search(&self, words: &str) -> Found {
        self.page(words, 0, DEFAULT_RESULTS).unwrap()
    }

    fn references(&self, words: &str) -> Vec<String> {
        self.search(words).results.into_iter().map(|hit| hit.source.reference).collect()
    }

    fn all(&self, words: &str) -> Vec<String> {
        let (mut found, mut offset) = (vec![], Some(0));
        while let Some(at) = offset {
            let page = self.page(words, at, 20).unwrap();
            found.extend(page.results.into_iter().map(|hit| hit.source.reference));
            offset = page.next;
        }
        found
    }

    fn open(&self, reference: &str) -> Result<Opened, DomainError> {
        self.work.open(&Opening { reference: reference.into(), reach: Reach::Everything, offset: 0 })
    }

    fn sql(&self, sql: &str) {
        self.history.connection.execute_batch(sql).unwrap();
        self.history.commit(START + 2 * HOUR);
    }

    fn indexed(&self) -> BTreeSet<(i64, String)> {
        let index = Connection::open(&self.work.index).unwrap();
        index.prepare("SELECT id,reference FROM entries").unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }
}

fn texts<'a>(opened: &'a Opened, name: &str) -> Vec<&'a str> {
    opened.parts.iter().filter(|part| part.name == name).map(|part| part.text.as_str()).collect()
}

fn refused<T: std::fmt::Debug>(answer: Result<T, DomainError>) -> (String, String) {
    let error = answer.unwrap_err();
    (error.code.to_string(), error.message.to_string())
}

// spec: finished-work/search/what-is-searched [unit]
#[test]
fn results_come_from_ended_work_and_from_nothing_still_open() {
    let world = World::new();
    for (request, closed) in [("closed", true), ("open", false)] {
        world.history.request(request, "The marmot", "Do it", Some("shop"));
        if !closed {
            world.sql(&format!("UPDATE requests SET closed=0 WHERE id='{request}'"));
        }
        for state in ["done", "cancelled", "running"].into_iter().filter(|state| !closed || *state != "running") {
            let task = format!("{state}-of-{request}");
            world.history.task(&task, request, "The marmot", state, Some("shop"), START);
            world.history.card_of_task(&task, Card::question(&format!("asked-{task}"), "The marmot?").answered("both", None, "ana"));
            world.history.card_of_task(&task, Card::delivery(&format!("gave-{task}"), "The marmot", "Done"));
        }
    }
    let ended = ["done-of-closed", "cancelled-of-closed", "done-of-open", "cancelled-of-open"];
    let expected: BTreeSet<String> = ended.iter().flat_map(|task| [format!("task:{task}"), format!("decision:asked-{task}"), format!("delivery:gave-{task}")]).chain(["request:closed".into()]).collect();
    assert_eq!(world.all("marmot").into_iter().collect::<BTreeSet<_>>(), expected);
}

// spec: finished-work/search/how-words-match [unit]
#[test]
fn a_result_holds_every_word_whatever_its_case_accents_and_order() {
    let world = World::with_task();
    for (id, title) in [("whole", "Revisión rápida del Árbol"), ("plain", "ARBOL: revision RAPIDA"), ("part", "Revisión del árbol"), ("other", "Rápida")] {
        world.history.task(id, "request", title, "done", Some("shop"), START);
    }
    for words in ["revision rapida arbol", "ÁRBOL RÁPIDA REVISIÓN", "Rapida Árbol revisión"] {
        assert_eq!(world.references(words).into_iter().collect::<BTreeSet<_>>(), BTreeSet::from(["task:whole".to_owned(), "task:plain".to_owned()]), "{words}");
    }
}

// spec: finished-work/search/what-a-result-says [unit]
#[test]
fn every_kind_of_result_says_where_when_how_and_who() {
    let world = World::new();
    world.history.request("asked", "Marmot request", "Do it", Some("shop"));
    world.history.task("fed", "asked", "Marmot task", "cancelled", Some("shop"), START + 4 * HOUR);
    world.history.card_of_task("fed", Card::delivery("result", "Marmot result", "").at(START + 2 * HOUR));
    world.history.card_of_task("fed", Card::question("choice", "Marmot choice").answered("both", None, "ana").at(START + 3 * HOUR));
    let said: Vec<_> = world.search("marmot").results.into_iter().map(|hit| {
        assert_eq!(hit.source.request.id, "asked");
        (hit.source.reference, hit.source.task.map(|task| task.id), hit.source.date, hit.source.ended, hit.source.answered_by)
    }).collect();
    let task = || Some("fed".to_owned());
    let at = |hour: u8| format!("2026-11-01T0{hour}:00:00Z");
    let mut expected = vec![
        ("request:asked".to_owned(), None, at(4), "closed".to_owned(), None),
        ("task:fed".to_owned(), task(), at(4), "cancelled".to_owned(), None),
        ("decision:choice".to_owned(), task(), at(3), "cancelled".to_owned(), Some("user".to_owned())),
        ("delivery:result".to_owned(), task(), at(2), "cancelled".to_owned(), None),
    ];
    let mut said = said;
    said.sort();
    expected.sort();
    assert_eq!(said, expected);
}

// spec: finished-work/search/which-results-come-first [unit]
#[test]
fn titles_come_before_bodies_and_the_newest_before_the_oldest_in_each() {
    let world = World::with_task();
    for hour in [3, 9, 1, 7, 5] {
        world.history.task(&format!("t{hour}"), "request", "marmot", "done", Some("shop"), START + hour * HOUR);
        world.history.card_of_task("task", Card::delivery(&format!("d{hour}"), "Done", "marmot").at(START + (hour + 100) * HOUR));
    }
    let expected: Vec<String> = ["task:t", "delivery:d"].into_iter().flat_map(|kind| [9, 7, 5, 3, 1].map(|hour| format!("{kind}{hour}"))).collect();
    assert_eq!(world.references("marmot"), expected);
}

// spec: finished-work/search/what-is-searched/each-part-of-finished-work-is-found-by-its-own-words [unit]
#[test]
fn each_part_of_finished_work_is_found_by_its_own_words() {
    let question = || Card::question("card", "Which one?");
    type Write = Box<dyn Fn(&World)>;
    let places: Vec<(&str, Kind, Write)> = vec![
        ("the text of the request", Kind::Request, Box::new(|w| w.sql("UPDATE requests SET body='See the marmot'"))),
        ("the answer of the request", Kind::Request, Box::new(|w| w.sql("UPDATE requests SET answer='See the marmot'"))),
        ("the title of the task", Kind::Task, Box::new(|w| w.sql("UPDATE tasks SET title='See the marmot'"))),
        ("the reason it was cancelled", Kind::Task, Box::new(|w| w.sql("UPDATE tasks SET state='cancelled'; INSERT INTO task_cancel_reason VALUES('task','The marmot left')"))),
        ("the title of its result", Kind::Delivery, Box::new(|w| w.history.card_of_task("task", Card::delivery("card", "The marmot", "Done")))),
        ("the body of its result", Kind::Delivery, Box::new(|w| w.history.card_of_task("task", Card::delivery("card", "Done", "The marmot")))),
        ("the plan of its result", Kind::Delivery, Box::new(|w| w.history.card_of_task("task", Card::delivery("card", "Done", "Done").with("plan", json!("- [ ] Feed the marmot"))))),
        ("the title of a question", Kind::Decision, Box::new(|w| w.history.card_of_task("task", Card::question("card", "Which marmot?").answered("both", None, "ana")))),
        ("the content of a question", Kind::Decision, Box::new(move |w| w.history.card_of_task("task", question().with("content", json!({"kind": "options", "body": "The marmot"})).answered("both", None, "ana")))),
        ("an option of a question", Kind::Decision, Box::new(move |w| w.history.card_of_task("task", Card { options: json!([{"id": "both", "label": "Both"}, {"id": "m", "label": "One", "description": "Only the marmot"}]), ..question() }.answered("both", None, "ana")))),
        ("what the user answered", Kind::Decision, Box::new(move |w| w.history.card_of_task("task", question().answered("both", Some("With the marmot"), "ana")))),
        ("the changes the user asked for", Kind::Decision, Box::new(|w| { w.history.card_of_task("task", Card::delivery("card", "Done", "Done")); w.history.change("card", "ana", "Add the marmot", START) })),
    ];
    for (place, kind, write) in places {
        let world = World::with_task();
        write(&world);
        let found = world.search("marmot");
        assert_eq!(found.results.iter().map(|hit| hit.source.kind).collect::<Vec<_>>(), [kind], "{place}");
        assert_eq!(found.total, 1, "{place}");
    }
}

// spec: finished-work/search/what-is-searched/what-is-not-finished-work-is-not-found [unit]
#[test]
fn what_is_not_finished_work_is_not_found() {
    let marmot = || Card::question("card", "The marmot?");
    type Write = Box<dyn Fn(&World)>;
    let places: Vec<(&str, Write)> = vec![
        ("an open request", Box::new(|w| w.sql("UPDATE requests SET body='The marmot',closed=0"))),
        ("a running task", Box::new(|w| w.sql("UPDATE tasks SET title='The marmot',state='running',running_reason='working'"))),
        ("a question answered in a running task", Box::new(move |w| { w.history.card_of_task("task", marmot().answered("both", None, "ana")); w.sql("UPDATE tasks SET state='running',running_reason='working'") })),
        ("a notice", Box::new(|w| w.history.card_of_task("task", Card::notice("card", "The marmot")))),
        ("a question nobody answered", Box::new(move |w| w.history.card_of_task("task", marmot()))),
        ("a withdrawn delivery", Box::new(|w| w.history.card_of_task("task", Card { withdrawn: true, ..Card::delivery("card", "The marmot", "") }))),
        ("a permission", Box::new(move |w| w.history.card_of_task("task", marmot().with("kind", json!("authorize")).answered("both", None, "ana")))),
        ("a card of Alondra's own", Box::new(move |w| w.history.card_of_task("task", Card { author: "system", ..marmot() }.answered("both", None, "ana")))),
        ("a message to keep the agents running", Box::new(|w| w.sql("UPDATE requests SET body='The marmot'; INSERT INTO maintenance_requests VALUES('request')"))),
    ];
    for (place, write) in places {
        let world = World::with_task();
        write(&world);
        assert_eq!(world.search("marmot").total, 0, "{place}");
        assert_eq!(world.search("task").total, usize::from(!place.contains("running task")), "{place}: the rest of the task is found");
    }
}

// spec: finished-work/search/what-is-searched/a-reopened-task-leaves-the-results-until-it-ends-again [unit]
#[test]
fn a_reopened_task_leaves_the_results_until_it_ends_again() {
    let world = World::with_task();
    world.sql("UPDATE tasks SET title='The marmot'");
    assert_eq!(world.search("marmot").total, 1);
    world.history.state("task", "running", START + 3 * HOUR);
    assert_eq!(world.search("marmot").total, 0);
    world.history.state("task", "done", START + 4 * HOUR);
    assert_eq!(world.search("marmot").total, 1);
}

// spec: finished-work/search/how-words-match/case-and-accents-make-no-difference [unit]
#[test]
fn case_and_accents_make_no_difference() {
    for (title, words) in [
        ("Revisión de la conexión", "revision"), ("Revision of the connection", "REVISIÓN"), ("Año nuevo", "ano"), ("Borrar el worktree", "worktree BORRAR"),
        ("Revisión", "revisio\u{301}n"),
    ] {
        let world = World::with_task();
        world.history.connection.execute("UPDATE tasks SET title=?1", [title]).unwrap();
        assert_eq!(world.references(words), ["task:task"], "{title} by {words}");
    }
}

// spec: finished-work/search/how-words-match/a-word-finds-the-words-that-start-with-it [unit]
#[test]
fn a_word_finds_the_words_that_start_with_it() {
    let world = World::with_task();
    for (n, title) in ["Clean worktrees", "Clean the worktree", "Clean the tree"].into_iter().enumerate() {
        world.history.task(&format!("t{n}"), "request", title, "done", None, START + n as i64 * HOUR);
    }
    assert_eq!(world.references("worktree"), ["task:t1", "task:t0"]);
}

// spec: finished-work/search/how-words-match/every-word-has-to-be-in-the-same-request-title-delivery-or-decision [unit]
#[test]
fn every_word_has_to_be_in_the_same_entry() {
    let world = World::with_task();
    world.history.card_of_task("task", Card::delivery("both", "Done", "The ledger had a conflict"));
    world.history.card_of_task("task", Card::delivery("one", "Done", "The ledger is fine"));
    assert_eq!(world.references("conflict ledger"), ["delivery:both"]);
}

// spec: finished-work/search/how-words-match/signs-are-never-read-as-search-commands [unit]
#[test]
fn signs_are_never_read_as_search_commands() {
    let world = World::with_task();
    world.sql("UPDATE tasks SET title='Fix task-close NOT retried (#1259)'");
    for words in ["task-close", "#1259", "\"task-close\"", "NOT retried", "retried*", "(retried", "fix - retried", "heading:fix OR", "^fix"] {
        let expected: &[&str] = if words == "heading:fix OR" { &[] } else { &["task:task"] };
        assert_eq!(world.references(words), expected, "{words}");
    }
}

// spec: finished-work/search/how-words-match/a-search-without-a-usable-text-is-refused [unit]
#[test]
fn a_search_without_a_usable_text_is_refused() {
    let world = World::with_task();
    for words in ["", "  ", "-- \"*\" !"] {
        assert_eq!(refused(world.page(words, 0, 10)), ("invalid_input".into(), "Write at least one word to search".into()), "{words}");
    }
    assert_eq!(refused(world.page(&"ñ".repeat(201), 0, 10)), ("invalid_input".into(), "Search with at most 200 characters".into()));
    assert!(world.page(&"ñ".repeat(200), 0, 10).is_ok());
}

// spec: finished-work/search/what-a-result-says/a-result-carries-its-source [unit]
#[test]
fn a_result_carries_its_source() {
    let world = World::new();
    world.history.request("retries", "Retries are slow", "Make them fast", None);
    world.history.task("wait", "retries", "Shorten the retry wait", "done", Some("shop"), START);
    world.history.pull_request("wait", "acme/shop", 41, "merged");
    world.history.card_of_task("wait", Card::delivery("result", "Faster", "Less backoff").at(START + 27 * 24 * HOUR + 10 * HOUR));
    let hit = serde_json::to_value(&world.search("backoff").results[0]).unwrap();
    assert_eq!(hit, json!({
        "reference": "delivery:result", "kind": "delivery", "date": "2026-11-28T10:00:00Z", "ended": "done", "project": "shop",
        "task": {"id": "wait", "title": "Shorten the retry wait"}, "request": {"id": "retries", "title": "Retries are slow"},
        "pull_requests": [{"name": "acme/shop#41", "state": "merged"}], "fragment": hit["fragment"],
    }));
    assert_eq!(texts(&world.open("delivery:result").unwrap(), "body"), ["Less backoff"]);
}

// spec: finished-work/search/what-a-result-says/a-result-says-how-its-work-ended [unit]
#[test]
fn a_result_says_how_its_work_ended() {
    for (sql, ended) in [
        ("UPDATE tasks SET title='marmot'", "done"),
        ("UPDATE tasks SET title='marmot',state='cancelled'", "cancelled"),
        ("UPDATE requests SET title='marmot'", "closed"),
        ("UPDATE requests SET title='marmot',withdrawn=1", "withdrawn"),
        ("UPDATE requests SET title='marmot'; INSERT INTO request_folds VALUES('request','task')", "folded"),
    ] {
        let world = World::with_task();
        world.sql(sql);
        assert_eq!(world.search("marmot").results.iter().map(|hit| hit.source.ended.as_str()).collect::<Vec<_>>(), [ended], "{sql}");
    }
}

// spec: finished-work/search/what-a-result-says/the-date-of-a-result-is-when-it-happened [unit]
#[test]
fn the_date_of_a_result_is_when_it_happened() {
    let world = World::new();
    world.history.request("asked", "Marmot request", "Do it", Some("shop"));
    world.history.request("alone", "Lonely marmot", "Tell me", Some("shop"));
    world.history.task("first", "asked", "Marmot task", "done", Some("shop"), START + 5 * HOUR);
    world.history.task("last", "asked", "Other", "cancelled", Some("shop"), START + 9 * HOUR);
    world.history.card_of_task("first", Card::delivery("result", "Marmot result", "").at(START + 3 * HOUR));
    world.history.card_of_task("first", Card::question("choice", "Marmot choice").answered("both", None, "ana").at(START + 2 * HOUR));
    let dates: std::collections::BTreeMap<String, String> = world.search("marmot").results.into_iter().map(|hit| (hit.source.reference, hit.source.date)).collect();
    let expected = [("task:first", "05"), ("delivery:result", "03"), ("decision:choice", "02"), ("request:asked", "09"), ("request:alone", "00")];
    assert_eq!(dates, expected.into_iter().map(|(reference, hour)| (reference.to_owned(), format!("2026-11-01T{hour}:00:00Z"))).collect());
}

// spec: finished-work/search/what-a-result-says/a-decision-says-who-made-it [unit]
#[test]
fn a_decision_says_who_made_it() {
    for (recipient, responder, by) in [("user", "ana", "user"), ("orchestrator", "alondra-orchestrator", "orchestrator"), ("agent", "node", "agent"), ("user", "alondra", "alondra"), ("orchestrator", "alondra", "alondra")] {
        let world = World::with_task();
        world.history.card_of_task("task", Card { recipient, ..Card::question("card", "Which?") }.answered("both", None, responder));
        let hit = world.search("Keep both").results.remove(0);
        assert_eq!((hit.answer.as_deref(), hit.source.answered_by.as_deref()), (Some("Keep both."), Some(by)), "{recipient} {responder}");
    }
}

// spec: finished-work/search/what-a-result-says/the-fragment-shows-the-words-where-they-were-found [unit]
#[test]
fn the_fragment_shows_the_words_where_they_were_found() {
    for filler in ["abcde fghi ", "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz-", "ñandú 🦙\n\n"] {
        let half = filler.chars().cycle().take(10_000).collect::<String>();
        let world = World::with_task();
        world.history.card_of_task("task", Card::delivery("card", "Done", &format!("{half} marmot {half}")));
        let fragment = world.search("marmot").results.remove(0).fragment;
        assert!(fragment.contains("marmot"), "{fragment}");
        assert!(fragment.chars().count() <= 300, "{} characters", fragment.chars().count());
        assert!(fragment.chars().all(|c| !c.is_control()), "{fragment:?}");
    }
}

// spec: finished-work/search/which-results-come-first/titles-first-then-the-newest [unit]
#[test]
fn titles_first_then_the_newest() {
    let day = |day: i64| START + (day - 1) * 24 * HOUR;
    let world = World::with_task();
    world.history.card_of_task("task", Card::delivery("new", "Done", "marmot").at(day(30)));
    world.history.card_of_task("task", Card::delivery("old", "Done", "marmot").at(day(20)));
    world.history.task("early", "request", "marmot", "done", Some("shop"), day(10));
    world.history.task("late", "request", "marmot", "done", Some("shop"), day(25));
    assert_eq!(world.references("marmot"), ["task:late", "task:early", "delivery:new", "delivery:old"]);
}

// spec: finished-work/search/which-results-come-first/results-come-in-pages [unit]
#[test]
fn results_come_in_pages() {
    let world = World::with_task();
    for n in 0..25 {
        world.history.task(&format!("t{n}"), "request", "marmot", "done", Some("shop"), START + n * HOUR);
    }
    for limit in [DEFAULT_RESULTS, 20] {
        let (mut seen, mut offset, mut first) = (vec![], Some(0), None);
        while let Some(at) = offset {
            let page = world.page("marmot", at, limit).unwrap();
            assert_eq!(page.total, 25);
            first.get_or_insert(page.results.len());
            seen.extend(page.results.into_iter().map(|hit| hit.source.reference));
            offset = page.next;
        }
        assert_eq!(first, Some(limit));
        assert_eq!((seen.len(), seen.into_iter().collect::<BTreeSet<_>>().len()), (25, 25));
    }
    assert_eq!(DEFAULT_RESULTS, 10);
}

// spec: finished-work/search/which-results-come-first/a-limit-over-20-is-refused [unit]
#[test]
fn a_limit_over_20_is_refused() {
    let world = World::with_task();
    for limit in [0, 21] {
        assert_eq!(refused(world.page("task", 0, limit)), ("invalid_input".into(), "Ask for 1 to 20 results".into()));
    }
}

// spec: finished-work/reading/a-decision-opens-with-what-was-asked-and-what-was-answered [unit]
#[test]
fn a_decision_opens_with_what_was_asked_and_what_was_answered() {
    let world = World::with_task();
    let options = json!([{"id": "both", "label": "Keep both", "description": "Nothing changes"}, {"id": "one", "label": "Keep one", "description": "The second goes"}]);
    world.history.card_of_task("task", Card { options, ..Card::question("card", "Two shelves") }.with("why", json!("The shop has no room"))
        .with("content", json!({"kind": "options", "body": "One shelf\n\nor two"})).answered("one", Some("The second is never used"), "ana").at(START + 5 * HOUR));
    let opened = world.open("decision:card").unwrap();
    assert_eq!(texts(&opened, "title"), ["Two shelves"]);
    assert_eq!(texts(&opened, "why"), ["The shop has no room"]);
    assert_eq!(texts(&opened, "body"), ["One shelf\n\nor two"]);
    assert_eq!(texts(&opened, "option"), ["Keep both\nNothing changes", "Keep one\nThe second goes"]);
    let answer = opened.parts.iter().find(|part| part.name == "answer").unwrap();
    assert_eq!((answer.text.as_str(), answer.by.as_deref(), answer.date.as_deref()), ("Keep one. The second is never used", Some("user"), Some("2026-11-01T05:00:00Z")));
    assert_eq!((opened.source.answered_by.as_deref(), opened.source.date.as_str(), opened.next), (Some("user"), "2026-11-01T05:00:00Z", None));
}

// spec: finished-work/reading/a-delivery-opens-with-its-body-its-plan-and-what-the-user-asked-to-change [unit]
#[test]
fn a_delivery_opens_with_its_body_its_plan_and_what_the_user_asked_to_change() {
    let world = World::with_task();
    world.history.pull_request("task", "acme/shop", 41, "merged");
    world.history.card_of_task("task", Card::delivery("card", "Done", "The whole body").with("plan", json!("- [ ] The whole plan")));
    world.history.change("card", "ana", "Use the short name", START + 5 * HOUR);
    world.history.change("card", "alondra", "The merge failed", START + 6 * HOUR);
    for reference in ["delivery:card", "change:0:card"] {
        let opened = world.open(reference).unwrap();
        assert_eq!((texts(&opened, "body"), texts(&opened, "plan")), (vec!["The whole body"], vec!["- [ ] The whole plan"]));
        let changes: Vec<_> = opened.parts.iter().filter(|part| part.name == "change").map(|part| (part.text.as_str(), part.by.as_deref(), part.date.as_deref())).collect();
        assert_eq!(changes, [("Use the short name", Some("user"), Some("2026-11-01T05:00:00Z"))]);
        assert_eq!(opened.source.pull_requests, [PullRequest { name: "acme/shop#41".into(), state: "merged".into() }]);
    }
}

// spec: finished-work/reading/a-task-and-a-request-open-with-what-they-hold [unit]
#[test]
fn a_task_and_a_request_open_with_what_they_hold() {
    let world = World::with_task();
    world.sql("UPDATE tasks SET state='cancelled'; INSERT INTO task_cancel_reason VALUES('task','No longer needed'); UPDATE requests SET body='Do it\nwell',answer='It was dropped'");
    world.history.card_of_task("task", Card::delivery("result", "What was built", "Text"));
    world.history.card_of_task("task", Card::question("choice", "Which one?").answered("both", None, "ana"));
    let task = world.open("task:task").unwrap();
    assert_eq!((texts(&task, "title"), texts(&task, "reason")), (vec!["The task"], vec!["No longer needed"]));
    assert_eq!((texts(&task, "delivery"), texts(&task, "decision")), (vec!["delivery:result · What was built"], vec!["decision:choice · Which one?"]));
    let request = world.open("request:request").unwrap();
    assert_eq!((texts(&request, "body"), texts(&request, "answer")), (vec!["Do it\nwell"], vec!["It was dropped"]));
    assert_eq!(texts(&request, "task"), ["task · The task · cancelled"]);
}

// spec: finished-work/reading/a-long-text-comes-in-pages-that-join-into-the-whole [unit]
#[test]
fn a_long_text_comes_in_pages_that_join_into_the_whole() {
    let mut body: String = "Año 🦙 niño\n".chars().cycle().take(40_000).collect();
    while body.len() < 50_000 { body.push('é'); }
    let world = World::with_task();
    world.history.card_of_task("task", Card::delivery("card", "Done", &body).with("plan", json!("- [ ] The plan")));
    let (mut joined, mut plan, mut offset, mut pages) = (String::new(), String::new(), Some(0), 0);
    while let Some(at) = offset {
        let page = world.work.open(&Opening { reference: "delivery:card".into(), reach: Reach::Everything, offset: at }).unwrap();
        assert!(page.parts.iter().map(|part| part.text.len()).sum::<usize>() <= 12_000);
        joined.extend(texts(&page, "body"));
        plan.extend(texts(&page, "plan"));
        offset = page.next;
        pages += 1;
    }
    assert!(joined == body, "the pages joined are the text");
    assert_eq!((plan.as_str(), pages > 4), ("- [ ] The plan", true));
}

// spec: finished-work/reading/a-text-alondra-shortened-long-ago-says-so [unit]
#[test]
fn a_text_alondra_shortened_long_ago_says_so() {
    let world = World::with_task();
    world.history.card_of_task("task", Card { shortened: true, ..Card::delivery("cut", "Done", "Short") });
    world.history.card_of_task("task", Card::delivery("whole", "Done", "Whole"));
    assert_eq!((world.open("delivery:cut").unwrap().shortened, world.open("delivery:whole").unwrap().shortened), (true, false));
}

// spec: finished-work/reading/work-that-is-open-again-does-not-open [unit]
#[test]
fn work_that_is_open_again_does_not_open() {
    let world = World::with_task();
    world.history.card_of_task("task", Card::delivery("card", "Done", "Text"));
    assert!(world.open("delivery:card").is_ok());
    world.history.state("task", "running", START + 3 * HOUR);
    for reference in ["delivery:card", "task:task", "delivery:missing", "nothing", "change:x"] {
        assert_eq!(refused(world.open(reference)).0, "not_found", "{reference}");
    }
}

// spec: finished-work/reading/searching-and-opening-change-nothing-of-the-work [unit]
#[test]
fn searching_and_opening_change_nothing_of_the_work() {
    let world = World::with_task();
    world.history.card_of_task("task", Card::delivery("card", "Done", "marmot"));
    let copy = || {
        let connection = &world.history.connection;
        let tables: Vec<String> = connection.prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        tables.into_iter().map(|table| {
            let mut query = connection.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = query.column_count();
            let rows: Vec<Vec<rusqlite::types::Value>> = query.query_map([], |row| (0..columns).map(|column| row.get(column)).collect()).unwrap().collect::<rusqlite::Result<_>>().unwrap();
            (table, rows)
        }).collect::<Vec<_>>()
    };
    let before = copy();
    assert_eq!(world.search("marmot").total, 1);
    world.open("delivery:card").unwrap();
    assert!(before == copy(), "the domain database holds what it held");
    assert!(!world.history.exists("SELECT 1 FROM interaction_reads"), "the result is still unread");
}

// spec: finished-work/index/a-missing-or-unusable-index-is-made-again-by-the-next-search [unit]
#[test]
fn a_missing_or_unusable_index_is_made_again_by_the_next_search() {
    let world = World::new();
    world.history.many(60, 300, 5);
    let before = world.all(&known_word(3));
    assert_eq!(before.len(), 5);
    let index = world.work.index.clone();
    let change = |sql: &str| Connection::open(&index).unwrap().execute_batch(sql).unwrap();
    type Damage<'a> = Box<dyn Fn() + 'a>;
    let damages: Vec<(&str, Damage)> = vec![
        ("deleted", Box::new(|| std::fs::remove_file(&index).unwrap())),
        ("cut in half", Box::new(|| { let file = std::fs::OpenOptions::new().write(true).open(&index).unwrap(); file.set_len(file.metadata().unwrap().len() / 2).unwrap() })),
        ("not an index", Box::new(|| std::fs::write(&index, "nothing of the kind".repeat(500)).unwrap())),
        ("empty", Box::new(|| std::fs::write(&index, "").unwrap())),
        ("another version", Box::new(|| change("PRAGMA user_version=99; DROP TABLE entries"))),
        ("another version with the same number", Box::new(|| change("DROP TABLE entries"))),
        ("other data", Box::new(|| change("UPDATE made_from SET epoch='other'; DELETE FROM words"))),
        ("another line of the same data", Box::new(|| change("UPDATE made_from SET command='other'; DELETE FROM words"))),
        ("data that is ahead", Box::new(|| change("UPDATE made_from SET revision=revision+1000; DELETE FROM words"))),
    ];
    for (state, damage) in damages {
        damage();
        assert_eq!(world.all(&known_word(3)), before, "{state}");
    }
}

// spec: finished-work/index/a-search-sees-what-ended-just-before-it [unit]
#[test]
fn a_search_sees_what_ended_just_before_it() {
    let world = World::with_task();
    world.history.task("next", "request", "The marmot", "running", Some("shop"), START);
    assert_eq!(world.search("marmot").total, 0);
    world.history.state("next", "done", START + HOUR);
    assert_eq!(world.references("marmot"), ["task:next"]);
    world.history.card_of_task("next", Card::question("late", "Later marmot").answered("both", None, "ana"));
    assert_eq!(world.search("marmot").total, 2, "a card answered after the task ended");
}

// spec: finished-work/index/only-what-changed-is-indexed-again [unit]
#[test]
fn only_what_changed_is_indexed_again() {
    let world = World::new();
    world.history.many(2_500, 2_500, 0);
    world.history.request("new", "New request", "Do it", Some("shop"));
    world.history.task("new", "new", "New task", "running", Some("shop"), START);
    world.search("invented");
    let before = world.indexed();
    world.history.card_of_task("new", Card::delivery("d1", "Done", ""));
    world.history.card_of_task("new", Card::delivery("d2", "Done", ""));
    world.history.card_of_task("new", Card::question("d3", "Which?").answered("both", None, "ana"));
    world.history.state("new", "done", START + HOUR);
    world.search("invented");
    let after = world.indexed();
    let of = |entries: Vec<&(i64, String)>| entries.into_iter().map(|(_, reference)| reference.clone()).collect::<BTreeSet<_>>();
    assert_eq!(of(after.difference(&before).collect()), ["task:new", "request:new", "delivery:d1", "delivery:d2", "decision:d3"].map(str::to_owned).into());
    assert_eq!(of(before.difference(&after).collect()), ["request:new".to_owned()].into(), "every other entry is the one it was");
}

// spec: finished-work/index/nothing-is-indexed-until-someone-searches [unit]
#[test]
fn nothing_is_indexed_until_someone_searches() {
    use crate::testing::execute;
    use alondra_domain_model::{Actor, Command};
    let world = World::new();
    let mut store = world.store();
    let orchestrator = Actor::Orchestrator { generation: 0 };
    execute(&mut store, &orchestrator, "request", Command::CreateRequest { request_id: "request".into(), body: "Do it".into(), auto_merge: false, maintenance: false, message: false });
    execute(&mut store, &orchestrator, "title", Command::TitleRequest { request_id: "request".into(), title: "Many".into() });
    for n in 0..100 {
        let id = format!("t{n}");
        execute(&mut store, &orchestrator, &format!("create-{n}"), Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: id.as_str().into(), request_id: "request".into(), title: format!("Marmot {n}"), agent_id: None,
            review_prs: false, dependencies: BTreeSet::new(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        execute(&mut store, &orchestrator, &format!("cancel-{n}"), Command::CancelTask { task_id: id.as_str().into(), reason: Some("Not needed".into()) });
        execute(&mut store, &Actor::System, &format!("clean-{n}"), Command::RecordTaskCleanup { task_id: id.as_str().into() });
    }
    assert!(!world.work.index.exists());
    assert!(store.load().unwrap().tasks.values().all(|task| task.state == alondra_domain_model::TaskState::Cancelled), "every task ended");
    assert_eq!(world.search("marmot").total, 100, "and the first search finds them all");
}

// spec: finished-work/index/two-first-searches-at-once-give-the-same-results [unit]
#[test]
fn two_first_searches_at_once_give_the_same_results() {
    let world = World::new();
    world.history.many(100, 600, 5);
    let start = std::sync::Barrier::new(2);
    let search = || {
        let work = StoredFinishedWork { database: world.work.database.clone(), index: world.work.index.clone() };
        let start = &start;
        move || {
            start.wait();
            work.search(&Search { words: known_word(2), reach: Reach::Everything, offset: 0, limit: 20 }).unwrap()
        }
    };
    let (one, other) = std::thread::scope(|scope| {
        let (one, other) = (scope.spawn(search()), scope.spawn(search()));
        (one.join().unwrap(), other.join().unwrap())
    });
    let after = world.page(&known_word(2), 0, 20).unwrap();
    assert_eq!(after.total, 10);
    assert_eq!((&one, &other), (&after, &after));
}

// spec: finished-work/index/an-index-that-cannot-be-written-stops-only-the-search [unit]
#[test]
fn an_index_that_cannot_be_written_stops_only_the_search() {
    let world = World::new();
    std::fs::create_dir(&world.work.index).unwrap();
    assert_eq!(refused(world.page("work", 0, 10)).0, "search_unavailable");
    let mut store = world.store();
    crate::testing::seeded(&mut store);
    assert!(store.load().unwrap().tasks.contains_key(&"task-1".into()), "the task is created");
}

// spec: finished-work/index/only-the-user-s-account-can-read-the-index-file [unit]
#[test]
fn only_the_users_account_can_read_the_index_file() {
    let world = World::with_task();
    world.search("task");
    assert_eq!(std::fs::metadata(&world.work.index).unwrap().permissions().mode() & 0o777, 0o600);
}

// spec: finished-work/index/a-history-of-the-real-size-is-found-whole [unit]
#[test]
fn a_history_of_the_real_size_is_found_whole() {
    let world = World::new();
    world.history.many(2_500, 15_600, 40);
    for word in 0..40 {
        let found = world.all(&known_word(word));
        let expected: BTreeSet<String> = (0..15_600).filter(|n| n % 60 == word).map(|n| format!("{}:card-{n}", if n % 3 == 0 { "decision" } else { "delivery" })).collect();
        assert_eq!(found.len(), expected.len(), "word {word}: each once");
        assert_eq!(found.into_iter().collect::<BTreeSet<_>>(), expected, "word {word}");
    }
}

// spec: finished-work/usage/the-count-does-not-go-with-the-index [unit]
#[test]
fn the_count_does_not_go_with_the_index() {
    let world = World::with_task();
    let mut store = world.store();
    for _ in 0..3 {
        world.search("task");
        store.count_finished_work_use(Reader::Agent, Use::Search { found: true }, START).unwrap();
    }
    std::fs::remove_file(&world.work.index).unwrap();
    world.search("task");
    store.count_finished_work_use(Reader::Agent, Use::Search { found: true }, START).unwrap();
    drop(store);
    assert_eq!(world.store().finished_work_uses(None).unwrap().agents, Uses { searches: 4, found: 4, opened: 0 });
}

#[test]
fn counting_a_use_keeps_the_state_the_store_holds_in_memory() {
    let world = World::new();
    let mut store = world.store();
    crate::testing::seeded(&mut store);
    store.count_finished_work_use(Reader::Agent, Use::Opening, START).unwrap();
    assert_eq!(store.cached_state().map(|(_, changes)| changes), Some(store.rows_written()));
}
