use super::*;

fn card() -> ViewDocument {
    let mut value = parity::view_fixture("card-question.json");
    value["sections"].as_array_mut().unwrap().truncate(1);
    value["title"] = json!("Weekly improvements");
    let card = &mut value["sections"][0]["items"][0];
    card["title"] = json!("Weekly improvements");
    card["need"] = json!("Review the improvements");
    card["meta"] = json!("Parcel · weekly review · Parcel");
    card["context"] = json!([{"icon":"task", "text":"Weekly improvements", "link":{"kind":"view", "key":"task:weekly-review"}}]);
    card["timestamps"] = json!([]);
    card["body"] = json!({"text":"# Weekly improvements\n\nThe complete report.", "truncated":false, "commentable":true});
    serde_json::from_value(value).unwrap()
}

fn app(view: ViewDocument) -> App {
    crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
    let (tx, _rx) = std::sync::mpsc::sync_channel(64);
    let mut app = App::new(tx);
    let mut home: ViewDocument =
        serde_json::from_value(parity::view_fixture("home-tui.json")).unwrap();
    for item in home
        .sections
        .iter_mut()
        .flat_map(|section| &mut section.items)
    {
        if let alondra_view_model::Item::Card(card) = item {
            card.timestamps.clear();
        }
    }
    app.on_msg(Msg::ViewHome(u64::MAX, Ok(home)));
    app.view_navigation.push(view.key.clone());
    app.card_view = Some(view);
    app
}

fn capture(app: &mut App) -> String {
    capture_at(app, 24)
}

fn capture_at(app: &mut App, height: u16) -> String {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, height)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            let row: String = (0..100).map(|x| buffer[(x, y)].symbol()).collect();
            format!("{}\n", row.trim_end())
        })
        .collect()
}

fn snapshot(name: &str, shown: &str) {
    if std::env::var_os("RECORD_CARD_AUDIT").is_some() {
        let out = std::path::PathBuf::from(std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").unwrap());
        std::fs::write(out.join(format!("{name}.txt")), shown).unwrap();
        return;
    }
    let root = std::path::PathBuf::from(std::env::var("TEST_SRCDIR").unwrap())
        .join(std::env::var("TEST_WORKSPACE").unwrap());
    let expected = std::fs::read_to_string(root.join(format!("fixtures/cli/{name}.txt"))).unwrap();
    assert_eq!(shown, expected, "{name}");
}

// spec: tui-copy.card-audit/project-once-in-the-row
#[test]
fn audit_12_project_occurs_once_in_the_row_snapshot() {
    let view = card();
    let mut card = view_render::typed_card(&view).unwrap().clone();
    card.title = "Parcel · Weekly improvements".into();
    let shown = view_render::card_row_lines(&card, 100, true)
        .into_iter()
        .map(|line| format!("{}\n", line.to_string().trim_end()))
        .collect::<String>();
    assert_eq!(shown.matches("Parcel").count(), 1, "{shown}");
    snapshot("audit-12-row", &shown);
}

// spec: tui-copy.card-audit/title-once-when-open
#[test]
fn audit_12_open_card_has_one_title_snapshot() {
    let mut app = app(card());
    app.open_reader();
    let shown = capture(&mut app);
    assert_eq!(shown.matches("Weekly improvements").count(), 1, "{shown}");
    assert!(shown.contains("Review the improvements"), "{shown}");
    snapshot("audit-12-title", &shown);
}

// spec: tui-copy.card-audit/open-card-keeps-its-content
#[test]
fn audit_13_open_card_keeps_checks_facts_and_full_report_snapshot() {
    let mut view = serde_json::to_value(card()).unwrap();
    view["sections"].as_array_mut().unwrap().push(json!({"id":"details", "collapsed":false, "items":[
        {"type":"facts", "items":[{"label":"PR", "value":"#42"}]},
        {"type":"checks", "summary":{"text":"All checks passed", "tone":"success"}, "items":[{"name":"Regression tests", "state":"pass"}]},
        {"type":"timeline", "entries":[{"at":"2026-11-07T09:00:00Z", "title":"Published", "text":"The release is available."}]},
        {"type":"markdown", "text":"## Full report\n\nThe detail includes the measured outcome.", "truncated":false, "commentable":true}
    ]}));
    let mut app = app(serde_json::from_value(view).unwrap());
    app.open_reader();
    // Local time formatting has its own tests; keep this content snapshot independent of the host timezone.
    let time = view_render::format_time(
        "2026-11-07T09:00:00Z",
        alondra_view_model::TimeFormat::Absolute,
    );
    let shown = capture_at(&mut app, 32).replace(&time, "YYYY-MM-DD HH:MM");
    for text in [
        "PR: #42",
        "All checks passed",
        "Regression tests",
        "Published",
        "The release is available.",
        "measured outcome",
    ] {
        assert!(shown.contains(text), "missing {text}: {shown}");
    }
    snapshot("audit-13-content", &shown);
}

// spec: tui-copy.card-audit/seen-notice-does-not-cover-the-next-card
#[test]
fn audit_14_seen_notice_does_not_cover_the_next_card_snapshot() {
    let view = card();
    let first = view_render::typed_card(&view).unwrap().clone();
    let mut next = first.clone();
    next.id = "next-card".into();
    next.link = Some(alondra_view_model::Link::View {
        key: "card:next-card".into(),
    });
    next.title = "Next report".into();
    next.context.clear();
    next.body.as_mut().unwrap().text = "The next report stays readable.".into();
    let mut next_view = view.clone();
    next_view.key = "card:next-card".into();
    next_view.title = Some(next.title.clone());
    next_view.sections[0].items = vec![alondra_view_model::Item::Card(next.clone())];
    let mut app = app(view);
    for status in [
        app.view_status.as_mut().unwrap(),
        &mut app.home_view.as_mut().unwrap().status,
    ] {
        status
            .counts
            .iter_mut()
            .find(|count| count.id == "inbox")
            .unwrap()
            .value = 2;
    }
    app.home_view.as_mut().unwrap().sections.truncate(1);
    let section = &mut app.home_view.as_mut().unwrap().sections[0];
    section.count = Some(2);
    section.items = vec![
        alondra_view_model::Item::Card(first.clone()),
        alondra_view_model::Item::Card(next),
    ];
    app.sel = Some(Key(first.id.clone()));
    let request = crate::client::Client::action_body("test-epoch", "seen:first@1", None, json!({}));
    app.submit_view_request(
        request.clone(),
        Some(Acting {
            origin: Key(first.id),
            stamp: None,
            hides: true,
            label: "Mark as seen".into(),
        }),
    );
    app.on_msg(Msg::ViewAction {
        request,
        result: Ok(ViewActionReply::Outcome(Outcome {
            kind: OutcomeKind::Done,
            title: "Marked as seen.".into(),
            body: None,
            next: None,
        })),
    });
    app.on_msg(Msg::ViewCard {
        key: next_view.key.clone(),
        result: Ok(next_view),
    });
    let shown = capture(&mut app);
    assert!(
        shown.contains("Next report") && !shown.contains("Weekly improvements"),
        "the answered card leaves and the next one remains visible: {shown}"
    );
    assert!(
        shown
            .lines()
            .find(|line| line.contains("✓ Marked as seen."))
            .unwrap()
            .trim_start()
            .starts_with('✓'),
        "the notice has its own row outside the card: {shown}"
    );
    assert!(shown.contains("✓ Marked as seen."), "{shown}");
    snapshot("audit-14-notice", &shown);
}

// spec: tui-copy.card-audit/header-and-list-count-the-same
#[test]
fn audit_15_header_and_list_use_one_received_state_snapshot() {
    let mut app = app(card());
    app.view_navigation.clear();
    app.card_view = None;
    let home = app.home_view.as_mut().unwrap();
    home.sections.truncate(1);
    home.sections[0].items.truncate(1);
    home.sections[0].count = Some(1);
    home.status
        .counts
        .iter_mut()
        .find(|count| count.id == "inbox")
        .unwrap()
        .value = 1;
    let mut status = home.status.clone();
    status
        .counts
        .iter_mut()
        .find(|count| count.id == "inbox")
        .unwrap()
        .value = 0;
    app.on_msg(Msg::ViewFeed(Ok(crate::client::ViewsFeed {
        protocol: alondra_view_model::VIEWS_PROTOCOL,
        cursor: "new-status".into(),
        data_epoch: "test-epoch".into(),
        status,
        stale: vec!["home".into()],
        reset: false,
        superseded: false,
        service: None,
    })));
    let shown = capture(&mut app);
    assert!(
        shown.contains("Inbox 1") && shown.contains("WAITING FOR YOU 1"),
        "the list still contains the one-card home revision: {shown}"
    );
    snapshot("audit-15-counts", &shown);
}
