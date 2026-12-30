use super::*;

/// 09:00 UTC of a day of November or December of 2026.
fn morning(month: i64, day: i64) -> i64 {
    START + (if month == 12 { 30 } else { 0 } + day - 1) * DAY + 9 * HOUR
}

impl Server {
    /// Writes into the history of a daemon that is already open.
    fn write(&self, write: impl FnOnce(&FinishedHistory)) {
        let history = FinishedHistory::on(&alondra_engine_ports::journal::active_path(&self._home));
        write(&history);
    }

    async fn setbacks(&self, bearer: &str, extra: Value) -> Value {
        let mut body = json!({"setbacks": true});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.post("search", Some(bearer), body).await
    }

    async fn between(&self, bearer: &str, since: &str, until: &str) -> Value {
        self.setbacks(bearer, json!({"since": since, "until": until})).await
    }

    /// Every setback of the first days of December, as the orchestrator lists them.
    async fn december(&self) -> Value {
        self.between(&self.orchestrator(), "2026-12-01T00:00:00Z", "2026-12-20T00:00:00Z").await
    }
}

fn hits(listed: &Value) -> &Vec<Value> {
    listed["results"].as_array().unwrap_or_else(|| panic!("{listed}"))
}

fn tasks(listed: &Value) -> Vec<&str> {
    hits(listed).iter().map(|hit| hit["task"]["id"].as_str().unwrap()).collect()
}

fn ended(history: &FinishedHistory, id: &str, state: &str, project: &str, at: i64) {
    let request = format!("{id}-request");
    history.request(&request, "A request", "Do it", Some(project));
    history.task(id, &request, id, state, Some(project), at);
}

/// A delivery of `task` the user sent back.
fn sent_back(history: &FinishedHistory, task: &str, asked: &str, at: i64) {
    let card = format!("{task}-delivery");
    if !history.exists(&format!("SELECT 1 FROM interactions WHERE id='{card}'")) {
        history.card_of_task(task, Card::delivery(&card, "The result", "Text"));
    }
    history.change(&card, "david", asked, at);
}

fn answered(history: &FinishedHistory, task: &str, card: &str, text: &str, responder: &str) {
    let mut question = Card::question(card, "Which one?").answered("both", Some(text), "someone");
    if responder == "orchestrator" {
        question.recipient = "orchestrator";
    }
    history.card_of_task(task, question);
}

fn offering(option: &str, card: Card) -> Card {
    Card { options: json!([{"id": option, "label": "Go ahead"}, {"id": "no", "label": "Do not"}]), ..card }
}

fn round(state: &str, findings: &str) -> Value {
    json!({"number": 1, "head": "h", "implemented": "h", "items": [], "state": state, "findings": findings})
}

fn one_change(history: &FinishedHistory, task: &str, project: &str, at: i64) {
    ended(history, task, "done", project, at);
    sent_back(history, task, "Rename marmot", at);
}

/// A delivery the user sent back, retired once a later one took its place.
fn replaced_after_being_sent_back(history: &FinishedHistory) {
    let first = Card { withdrawn: true, ..Card::delivery("work-delivery", "The result", "Text") };
    history.card_of_task("work", first);
    history.change("work-delivery", "david", "Rename marmot", morning(12, 6));
    history.card_of_task("work", Card::delivery("later", "The result again", "Text"));
}

async fn over_one_task(write: impl FnOnce(&FinishedHistory)) -> Server {
    Server::over(|history| {
        ended(history, "work", "done", "shop", morning(12, 7));
        write(history);
    }).await
}

async fn single(write: impl FnOnce(&FinishedHistory)) -> Value {
    over_one_task(write).await.december().await
}

// spec: finished-work/setbacks/what-is-a-setback
// spec: finished-work/setbacks/what-is-a-setback/each-setback-is-listed-once-with-its-kind
#[tokio::test]
async fn each_setback_is_listed_once_with_its_kind() {
    let cases: [(&str, fn(&FinishedHistory)); 4] = [
        ("change", |history| sent_back(history, "work", "Rename marmot", morning(12, 6))),
        ("change", replaced_after_being_sent_back),
        ("validation", |history| history.validation("work", &json!({"rounds": [round("failed", "marmot untested")]}))),
        ("answer", |history| answered(history, "work", "choice", "Use marmot", "user")),
    ];
    for (kind, write) in cases {
        let server = over_one_task(write).await;
        let listed = server.december().await;
        assert_eq!((hits(&listed).len(), &hits(&listed)[0]["kind"]), (1, &json!(kind)), "{listed}");
        assert!(hits(&listed)[0]["fragment"].as_str().unwrap().contains("marmot"), "{listed}");
        let opened = server.post("open", Some(&server.orchestrator()), json!({"reference": hits(&listed)[0]["reference"]})).await;
        assert!(opened["parts"].to_string().contains("marmot"), "{opened}");
    }
}

// spec: finished-work/setbacks/what-is-a-setback/what-is-no-setback-is-not-listed
#[tokio::test]
async fn what_is_no_setback_is_not_listed() {
    let cases: [(&str, fn(&FinishedHistory)); 6] = [
        ("accepted", |history| history.card_of_task("work", Card::delivery("result", "The result", "Text"))),
        ("delivered round", |history| history.validation("work", &json!({"rounds": [round("delivered", "all met")]}))),
        ("conflicts", |history| {
            history.card_of_task("work", Card::delivery("result", "The result", "Text"));
            history.change("result", "alondra", "The merge failed", morning(12, 6));
            history.connection.execute("UPDATE delivery_feedback SET user_id='alondra',instruction='conflicts'", []).unwrap();
        }),
        ("orchestrator answered", |history| answered(history, "work", "choice", "Use marmot", "orchestrator")),
        ("permission", |history| {
            history.card_of_task("work", offering("allow", Card::question("permit", "Run it?").with("kind", json!("authorize"))).answered("allow", None, "david"));
            history.hold("permit", "permission");
        }),
        ("plan approved", |history| {
            history.card_of_task("work", offering("approve", Card::question("plan", "The plan")).answered("approve", None, "david"));
            history.hold("plan", "plan");
        }),
    ];
    for (case, write) in cases {
        let listed = single(write).await;
        assert_eq!((hits(&listed).len(), &listed["total"]), (0, &json!(0)), "{case}: {listed}");
    }
}

// spec: finished-work/setbacks/what-is-a-setback/a-cancelled-task-counts-and-one-that-is-still-open-does-not
#[tokio::test]
async fn a_cancelled_task_counts_and_an_open_one_does_not() {
    let server = Server::over(|history| {
        ended(history, "cancelled-work", "cancelled", "shop", morning(12, 7));
        sent_back(history, "cancelled-work", "Rename marmot", morning(12, 6));
    }).await;
    // Written once the daemon is open: opening asks a lifecycle journal of every open task.
    server.write(|history| {
        ended(history, "running-work", "running", "shop", morning(12, 7));
        sent_back(history, "running-work", "Rename marmot", morning(12, 6));
    });
    assert_eq!(tasks(&server.december().await), ["cancelled-work"]);
}

// spec: finished-work/setbacks/which-period-is-listed
// spec: finished-work/setbacks/which-period-is-listed/the-start-is-inside-the-period-and-the-end-is-not
#[tokio::test]
async fn the_start_is_inside_the_period_and_the_end_is_not() {
    let server = Server::over(|history| {
        one_change(history, "seventh", "shop", morning(12, 7));
        one_change(history, "tenth", "shop", morning(12, 10) + 3 * HOUR);
        one_change(history, "fourteenth", "shop", morning(12, 14));
    }).await;
    let listed = server.between(&server.orchestrator(), "2026-12-07T09:00:00Z", "2026-12-14T09:00:00Z").await;
    assert_eq!(tasks(&listed), ["seventh", "tenth"]);
}

// spec: finished-work/setbacks/which-period-is-listed/a-setback-goes-with-the-end-of-its-task
#[tokio::test]
async fn a_setback_goes_with_the_end_of_its_task() {
    let server = Server::over(|history| {
        ended(history, "work", "done", "shop", morning(12, 10));
        sent_back(history, "work", "Rename marmot", morning(12, 5));
    }).await;
    let listed = server.between(&server.orchestrator(), "2026-12-07T09:00:00Z", "2026-12-14T09:00:00Z").await;
    assert_eq!(tasks(&listed), ["work"]);
    assert!(hits(&listed)[0]["date"].as_str().unwrap().starts_with("2026-12-05"), "{listed}");
}

// spec: finished-work/setbacks/which-period-is-listed/a-list-that-cannot-be-made-is-refused
#[tokio::test]
async fn a_list_that_cannot_be_made_is_refused() {
    let server = Server::over(|_| {}).await;
    let cases = [
        (json!({"words": "marmot"}), "Send words or setbacks, not both"),
        (json!({"since": "last week"}), "Write since and until as 2026-12-07T09:00:00Z"),
        (json!({"since": "2026-12-14T09:00:00Z", "until": "2026-12-07T09:00:00Z"}), "since must be earlier than until"),
        (json!({}), "Say since when, as 2026-12-07T09:00:00Z"),
    ];
    for (asked, message) in cases {
        let refused = server.setbacks(&server.agent("ana"), asked).await;
        assert_eq!((&refused["code"], &refused["message"]), (&json!("invalid_input"), &json!(message)), "{refused}");
    }
}

// spec: finished-work/setbacks/how-setbacks-are-read
// spec: finished-work/setbacks/how-setbacks-are-read/results-are-in-the-order-of-their-tasks-and-come-in-pages
#[tokio::test]
async fn results_go_in_the_order_of_their_tasks_and_come_in_pages() {
    let server = Server::over(|history| {
        for n in (0..12).rev() {
            let task = format!("work-{n:02}");
            ended(history, &task, "done", "shop", morning(12, 1) + n * HOUR);
            for asked in ["First", "Second"] {
                sent_back(history, &task, asked, morning(12, 1));
            }
        }
    }).await;
    let (mut offset, mut pages, mut listed) = (0, vec![], vec![]);
    loop {
        let page = server.setbacks(&server.orchestrator(), json!({"since": "2026-12-01T00:00:00Z", "until": "2026-12-20T00:00:00Z", "offset": offset})).await;
        assert_eq!(page["total"], 24);
        pages.push(hits(&page).len());
        listed.extend(hits(&page).iter().map(|hit| (hit["task"]["id"].as_str().unwrap().to_owned(), hit["reference"].as_str().unwrap().to_owned())));
        match page["next"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(pages, [10, 10, 4]);
    let order: Vec<String> = (0..12).flat_map(|n| std::iter::repeat_n(format!("work-{n:02}"), 2)).collect();
    assert_eq!(listed.iter().map(|(task, _)| task.clone()).collect::<Vec<_>>(), order);
    let mut references: Vec<&String> = listed.iter().map(|(_, reference)| reference).collect();
    references.sort();
    references.dedup();
    assert_eq!(references.len(), 24);
}

// spec: finished-work/setbacks/how-setbacks-are-read/a-validation-that-was-sent-back-opens-with-its-reasons
#[tokio::test]
async fn a_validation_sent_back_opens_with_its_reasons() {
    let findings = "f".repeat(3000);
    let reasons = ["The test stubs the clock ".repeat(20), "Nothing reads the field ".repeat(20)];
    let server = Server::over(|history| {
        ended(history, "work", "done", "shop", morning(12, 7));
        let item = |subject: &str| json!({"subject": subject, "kind": "check", "inputs": "i", "state": "unmet"});
        let record = |subject: &str, reasoning: &str| json!({"subject": subject, "kind": "check", "inputs": "i", "verdict": "unmet", "round": 1, "generation": 1, "reasoning": reasoning, "revision": 1});
        let mut failed = round("failed", &findings);
        failed["items"] = json!([item("billing/one"), item("billing/two")]);
        history.validation("work", &json!({"rounds": [failed], "records": [record("billing/one", &reasons[0]), record("billing/two", &reasons[1])]}));
    }).await;
    let reference = hits(&server.december().await)[0]["reference"].clone();
    let orchestrator = server.orchestrator();
    let opened = server.post("open", Some(&orchestrator), json!({"reference": reference})).await;
    let texts: Vec<&str> = opened["parts"].as_array().unwrap_or_else(|| panic!("{opened}")).iter().map(|part| part["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["work".to_owned(), findings.clone(), format!("billing/one\n{}", reasons[0]), format!("billing/two\n{}", reasons[1])]);
    assert_eq!(opened["task"]["id"], "work");
}

fn every_kind(history: &FinishedHistory, project: &str) {
    let task = format!("{project}-work");
    ended(history, &task, "done", project, morning(12, 7));
    sent_back(history, &task, "Rename marmot", morning(12, 6));
    answered(history, &task, &format!("{project}-choice"), "Use marmot", "user");
    history.validation(&task, &json!({"rounds": [round("failed", "marmot untested")]}));
}

// spec: finished-work/setbacks/how-setbacks-are-read/an-agent-lists-only-the-setbacks-of-its-project
#[tokio::test]
async fn an_agent_lists_only_the_setbacks_of_its_project() {
    let server = Server::over(|history| {
        every_kind(history, "shop");
        every_kind(history, "blog");
    }).await;
    let agent = server.agent("ana");
    let listed = server.between(&agent, "2026-12-01T00:00:00Z", "2026-12-20T00:00:00Z").await;
    assert_eq!((tasks(&listed), &listed["total"]), (vec!["shop-work"; 3], &json!(3)));
    for hit in hits(&server.december().await).iter().filter(|hit| hit["project"] == "blog") {
        let refused = server.post("open", Some(&agent), json!({"reference": hit["reference"]})).await;
        assert_eq!(refused["code"], "not_found", "{hit}");
    }
}

// spec: finished-work/setbacks/how-setbacks-are-read/the-orchestrator-lists-every-project-or-the-one-it-names
#[tokio::test]
async fn the_orchestrator_lists_every_project_or_the_one_it_names() {
    let server = Server::over(|history| {
        one_change(history, "shop-work", "shop", morning(12, 7));
        one_change(history, "blog-work", "blog", morning(12, 8));
    }).await;
    assert_eq!(tasks(&server.december().await), ["shop-work", "blog-work"]);
    let shop = server.setbacks(&server.orchestrator(), json!({"since": "2026-12-01T00:00:00Z", "until": "2026-12-20T00:00:00Z", "project": "shop"})).await;
    assert_eq!(tasks(&shop), ["shop-work"]);
}

// spec: finished-work/setbacks/how-setbacks-are-read/a-list-of-setbacks-counts-as-one-search
#[tokio::test]
async fn a_list_of_setbacks_counts_as_one_search() {
    let server = Server::over(|history| {
        ended(history, "work", "done", "shop", morning(12, 7));
        for n in 0..25 {
            sent_back(history, "work", &format!("Change {n}"), morning(12, 6));
        }
    }).await;
    let agent = server.agent("ana");
    for offset in [0, 10, 20] {
        server.setbacks(&agent, json!({"since": "2026-12-01T00:00:00Z", "until": "2026-12-20T00:00:00Z", "offset": offset})).await;
    }
    let report = server.uses("all").await;
    assert_eq!((&report["agents"]["searches"], &report["agents"]["found"]), (&json!(1), &json!(1)), "{report}");
}

// spec: finished-work/setbacks/how-setbacks-are-read/listing-reads-only-the-tasks-of-the-period
#[tokio::test]
async fn listing_reads_only_the_tasks_of_the_period() {
    let server = Server::over(|_| {}).await;
    server.write(|history| {
        history.many(2500, 0, 0);
        history.connection.execute_batch("BEGIN").unwrap();
        for n in 0..2500 {
            let (task, card) = (format!("task-{n}"), format!("delivery-{n}"));
            history.card_of_task(&task, Card::delivery(&card, "The result", "Text"));
            history.change(&card, "david", "Rename marmot", START);
            history.validation(&task, &json!({"rounds": []}));
        }
        history.connection.execute_batch("COMMIT").unwrap();
        // Reading a card or a validation of a task outside the period would now fail the list.
        history.connection.execute("UPDATE interactions SET card='{}' WHERE CAST(substr(task_id,6) AS INTEGER) NOT BETWEEN 100 AND 119", []).unwrap();
        history.connection.execute("UPDATE task_validations SET validation='{\"rounds\":1}' WHERE CAST(substr(task_id,6) AS INTEGER) NOT BETWEEN 100 AND 119", []).unwrap();
    });
    // `many` ends the n-th task n hours after 2026-11-01.
    let listed = server.between(&server.orchestrator(), "2026-11-05T04:00:00Z", "2026-11-06T00:00:00Z").await;
    assert_eq!(listed["total"], 20, "{listed}");
}

fn review(history: &FinishedHistory, schedule: &str, task: &str, state: &str, at: i64) {
    ended(history, task, state, "shop", at);
    history.run(schedule, task, "shop", at, false);
}

/// The answer to the agent "ana", whose task is the run of the schedule "weekly" of "shop" that
/// started on 2026-12-14 at 09:00, after what `before` writes.
async fn next_review(before: impl FnOnce(&FinishedHistory)) -> Value {
    let server = Server::over(|_| {}).await;
    server.write(|history| {
        before(history);
        history.run("weekly", "ana-task", "shop", morning(12, 14), false);
    });
    server.setbacks(&server.agent("ana"), json!({})).await
}

// spec: failure-review/window/where-the-period-starts
#[tokio::test]
async fn the_period_starts_where_the_run_before_started() {
    let cases: [(&str, fn(&FinishedHistory), &str); 6] = [
        ("no run before it", |_| {}, "2026-11-14T09:00:00Z"),
        ("a done run", |history| review(history, "weekly", "before", "done", morning(12, 7)), "2026-12-07T09:00:00Z"),
        ("a run waiting for the user", |history| review(history, "weekly", "before", "needs_you", morning(12, 7)), "2026-12-07T09:00:00Z"),
        ("one that never started", |history| {
            review(history, "weekly", "older", "done", morning(11, 30));
            ended(history, "unsent", "done", "shop", morning(12, 7));
            history.run("weekly", "unsent", "shop", morning(12, 7), true);
        }, "2026-11-30T09:00:00Z"),
        ("a cancelled one", |history| {
            review(history, "weekly", "older", "done", morning(11, 30));
            review(history, "weekly", "dropped", "cancelled", morning(12, 7));
        }, "2026-11-30T09:00:00Z"),
        ("a run of another project", |history| {
            ended(history, "blog-run", "done", "blog", morning(12, 7));
            history.run("weekly", "blog-run", "blog", morning(12, 7), false);
        }, "2026-11-14T09:00:00Z"),
    ];
    for (case, before, since) in cases {
        let listed = next_review(before).await;
        assert_eq!((&listed["since"], &listed["until"]), (&json!(since), &json!("2026-12-14T09:00:00Z")), "{case}: {listed}");
    }
}

// spec: failure-review/window/another-schedule-of-the-project-does-not-move-the-start
#[tokio::test]
async fn another_schedule_does_not_move_the_start() {
    let listed = next_review(|history| {
        review(history, "weekly", "before", "done", morning(12, 7));
        review(history, "other", "elsewhere", "done", morning(12, 13));
    }).await;
    assert_eq!(listed["since"], "2026-12-07T09:00:00Z", "{listed}");
}

// spec: failure-review/window/the-list-says-what-became-of-the-earlier-reviews
#[tokio::test]
async fn the_list_says_what_became_of_the_earlier_reviews() {
    let listed = next_review(|history| {
        for (task, number, state, day) in [("merged-review", Some(41), "merged", 1), ("closed-review", Some(52), "closed", 2), ("empty-review", None, "", 3)] {
            review(history, "weekly", task, "done", morning(12, day));
            if let Some(number) = number {
                history.pull_request(task, "acme/shop", number, state);
                history.card_of_task(task, Card::delivery(&format!("{task}-delivery"), "The review", "Text"));
            }
        }
    }).await;
    let reviews = listed["reviews"].as_array().unwrap_or_else(|| panic!("{listed}"));
    let told: Vec<_> = reviews.iter().map(|review| (review["task"]["id"].clone(), review["date"].clone(), review["state"].clone(), review["pull_requests"][0].clone(), review["reference"].clone())).collect();
    assert_eq!(told, [
        (json!("empty-review"), json!("2026-12-03T09:00:00Z"), json!("done"), Value::Null, Value::Null),
        (json!("closed-review"), json!("2026-12-02T09:00:00Z"), json!("done"), json!({"name": "acme/shop#52", "state": "closed"}), json!("delivery:closed-review-delivery")),
        (json!("merged-review"), json!("2026-12-01T09:00:00Z"), json!("done"), json!({"name": "acme/shop#41", "state": "merged"}), json!("delivery:merged-review-delivery")),
    ]);
}

// spec: failure-review/window/at-most-the-last-20-reviews-are-named
#[tokio::test]
async fn at_most_the_last_20_reviews_are_named() {
    let listed = next_review(|history| {
        for n in 0..25 {
            review(history, "weekly", &format!("review-{n:02}"), "done", morning(11, 1) + n * DAY);
        }
    }).await;
    let named: Vec<&str> = listed["reviews"].as_array().unwrap().iter().map(|review| review["task"]["id"].as_str().unwrap()).collect();
    assert_eq!(named, (5..25).rev().map(|n| format!("review-{n:02}")).collect::<Vec<_>>());
}

// spec: failure-review/window/a-review-still-open-is-named-without-a-reference
#[tokio::test]
async fn a_review_still_open_is_named_without_a_reference() {
    let listed = next_review(|history| {
        review(history, "weekly", "waiting", "needs_you", morning(12, 7));
        history.pull_request("waiting", "acme/shop", 60, "open");
        history.card_of_task("waiting", Card::delivery("waiting-delivery", "The review", "Text"));
    }).await;
    let review = &listed["reviews"][0];
    assert_eq!((&review["state"], &review["pull_requests"][0]["name"], review.get("reference")), (&json!("open"), &json!("acme/shop#60"), None), "{listed}");
}

// spec: failure-review/guide/every-provider-s-agent-can-read-the-guide
#[tokio::test]
async fn an_agent_reads_the_installed_guide_of_the_review() {
    let server = Server::over(|_| {}).await;
    let guide = server._home.join(alondra_engine_ports::plugins::NODE).join("skills/failure-review");
    std::fs::create_dir_all(&guide).unwrap();
    std::fs::write(guide.join("SKILL.md"), "The installed guide\n").unwrap();
    let answer: Value = server.http.post(format!("{}/tools/read-skill", server.base)).bearer_auth(server.agent("ana"))
        .json(&json!({"name": "failure-review"})).send().await.unwrap().json().await.unwrap();
    assert!(answer.to_string().contains("The installed guide"), "{answer}");
}
