// implements: github-reads
//! Pictures of the PR card flow and the usage indicator for review. Each state is drawn by the real terminal code into a
//! buffer and saved as an HTML page; `make tui-shots` turns the pages into PNGs.

use super::parity::view_fixture;
use super::*;
use alondra_domain_model::Refusal;
use alondra_views::Lang as ViewLang;
use ratatui::style::{Color, Modifier};

pub(super) const WIDTH: u16 = 120;
const HEIGHT: u16 = 34;
/// Rows enough for a delivery of twenty-six scenarios down to its last line.
const TALL: u16 = 62;
const CARD: &str = "hf-weekly-2026-09-30";

/// The card's own words as the server writes them in Spanish (`views/card.rs`).
const SPANISH: [(&str, &str); 7] = [
    ("Squash and merge", "Squash y merge"),
    ("Merge with a merge commit", "Hacer merge con merge commit"),
    ("Merging…", "Haciendo merge…"),
    ("Request changes", "Pedir cambios"),
    ("Close without merging", "Cerrar sin hacer merge"),
    ("Open on GitHub", "Abrir en GitHub"),
    ("Reply", "Responder"),
];

/// What the server writes in the home view the stack captures stand behind, as it writes it in Spanish.
const SPANISH_HOME: [(&str, &str); 14] = [
    ("2 questions · 3 to read · 0 tasks working", "2 preguntas · 3 por leer · 0 tareas trabajando"),
    ("Checks running", "Comprobaciones en curso"),
    ("Disk available", "Disco disponible"),
    ("Inbox", "Bandeja"),
    ("Memory", "Memoria"),
    ("To read", "Por leer"),
    ("Waiting for You", "Esperando por ti"),
    ("Tasks", "Tareas"),
    ("working", "trabajando"),
    ("waiting for you", "esperando por ti"),
    ("idle", "inactivo"),
    ("{count} task working", "{count} tarea trabajando"),
    ("{count} tasks working", "{count} tareas trabajando"),
    ("{count} to read", "{count} por leer"),
];

fn in_spanish(value: &mut serde_json::Value) {
    translate(value, &SPANISH);
}

fn translate(value: &mut serde_json::Value, words: &[(&str, &str)]) {
    match value {
        serde_json::Value::String(text) => {
            if let Some((_, spanish)) = words.iter().find(|(english, _)| english == text) {
                *text = (*spanish).to_owned();
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(|item| translate(item, words)),
        serde_json::Value::Object(map) => map.values_mut().for_each(|item| translate(item, words)),
        _ => {}
    }
}

fn app_with_the_pr_card(lang: crate::i18n::Lang) -> App {
    crate::i18n::set_for_this_thread(lang);
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    let mut app = App::new(tx);
    app.on_msg(Msg::home(Ok(serde_json::from_value(view_fixture("home-tui.json")).unwrap())));
    app.reconcile();
    app.sel = Some(Key(CARD.into()));
    the_card_arrives(&mut app, lang);
    app
}

fn the_card_arrives(app: &mut App, lang: crate::i18n::Lang) {
    let mut card = view_fixture("card-pr.json");
    card["key"] = format!("card:{CARD}").into();
    if lang == crate::i18n::Lang::Es {
        in_spanish(&mut card["sections"]);
    }
    app.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
}

fn merge_sent(lang: crate::i18n::Lang) -> (App, serde_json::Value) {
    let mut app = app_with_the_pr_card(lang);
    app.on_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
    let request = app.posted.borrow().last().unwrap().1.clone();
    (app, request)
}

fn answered(lang: crate::i18n::Lang, outcome: Outcome) -> App {
    let (mut app, request) = merge_sent(lang);
    app.on_msg(Msg::ViewAction { request, result: Ok(ViewActionReply::Outcome(outcome)) });
    the_card_arrives(&mut app, lang);
    app
}

/// The PR card while its task still works on a message of the user; `press` asks for the merge.
fn merge_over_an_unanswered_message(lang: crate::i18n::Lang, press: bool) -> App {
    let mut app = app_with_the_pr_card(lang);
    let mut card = view_fixture(if lang == crate::i18n::Lang::Es { "card-merge-unanswered-es-tui.json" } else { "card-merge-unanswered-tui.json" });
    card["key"] = format!("card:{CARD}").into();
    app.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
    if press {
        app.on_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
    }
    app
}

fn tasks(lang: crate::i18n::Lang) -> App {
    crate::i18n::set_for_this_thread(lang);
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    let mut app = App::new(tx);
    app.screen = Screen::Tasks;
    app.on_msg(Msg::home(Ok(serde_json::from_value(view_fixture("tasks-tui.json")).unwrap())));
    app.reconcile();
    app
}

fn usage(lang: crate::i18n::Lang, sheet: bool) -> App {
    let mut app = tasks(lang);
    app.view_status = Some(super::parity::status_with(super::parity::usage_gauges(lang)));
    if sheet {
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
    }
    app
}

/// The home screen with its queue while GitHub limits reads: the header carries the line the views write.
pub(super) fn github_limited(lang: crate::i18n::Lang) -> App {
    crate::i18n::set_for_this_thread(lang);
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    let mut app = App::new(tx);
    app.on_msg(Msg::home(Ok(serde_json::from_value(view_fixture("home-tui.json")).unwrap())));
    app.reconcile();
    let mut status = serde_json::to_value(super::parity::status_with(serde_json::json!([]))).unwrap();
    status["github_limit"] = serde_json::json!({
        "text": if lang == crate::i18n::Lang::Es { "GitHub limita las lecturas hasta las 16:20" } else { "GitHub limits reads until 16:20" },
        "tone": "warning",
    });
    app.view_status = Some(serde_json::from_value(status).unwrap());
    app
}

/// A crash report the final check refused, offering to build the rest without the file that failed.
fn crash_report_refused(lang: crate::i18n::Lang) -> App {
    let mut app = tasks(lang);
    let es = lang == crate::i18n::Lang::Es;
    app.build_crash_report("other".into(), if es { "El nodo se paró tras dormir el Mac" } else { "The node stopped after the Mac slept" }.into());
    let built = serde_json::json!({
        "schema": "alondra.report/1",
        "id": "r-20261027-0a1b2c3d",
        "dir": "/Users/ana/.alondra/reports/r-20261027-0a1b2c3d",
        "compressed_bytes": 48_000,
        "manifest": {
            "window": {"hours": 72},
            "sections": [
                {"name": "versions.json", "bytes": 210, "sha256": "a"},
                {"name": "machine.json", "bytes": 1_204, "sha256": "b"},
                {"name": "daemon.log", "bytes": 180_000, "sha256": "c"},
            ],
        },
        "check": {
            "passed": false,
            "hits": [{"section": "machine.json", "line": 14, "what": if es { "un email, en el campo launchd_job.ana@example.com" } else { "an email, in the field launchd_job.ana@example.com" }}],
            "send_rest_without": ["machine.json"],
        },
        "repo": "owner/reports",
    });
    app.on_msg(Msg::Report(super::crash_report::Answer::Built(Ok(built))));
    app
}

/// A message to Alondra the Mac refused: the whole error and the text kept, then the
/// draft back in the composer.
fn message_not_sent(lang: crate::i18n::Lang, reopened: bool) -> App {
    let mut app = tasks(lang);
    let es = lang == crate::i18n::Lang::Es;
    let target = Target::Message {
        key: None,
        message: ops::Message::to(None, ops::MessageKind::Message, String::new()),
        name: "Alondra".into(),
        title: String::new(),
    };
    app.compose(target, if es { "Publica la beta esta noche" } else { "Ship the beta tonight" });
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let error = if es {
        "El Mac rechazó la petición: el reloj de este ordenador va 312 s por detrás del suyo y la petición llegó caducada dos veces."
    } else {
        "The Mac refused the request: this computer's clock is 312 s behind its own and the request arrived expired twice."
    };
    app.on_msg(Msg::MessageSent { id: 1, result: Err((Delivery::Answered(Some(error.into())), error.into())) });
    if reopened {
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }
    app
}

/// The terminal closed with a message the Mac had refused and opened again: the message is
/// back as a draft, with the whole error.
fn message_after_restart(lang: crate::i18n::Lang) -> App {
    let root = crate::test_support::Directory::new();
    root.create_subdirectory("home");
    let home = root.join("home");
    let mut before = tasks(lang);
    before.open_outbox(&home);
    let es = lang == crate::i18n::Lang::Es;
    let target = Target::Message {
        key: None,
        message: ops::Message::to(None, ops::MessageKind::Message, String::new()),
        name: "Alondra".into(),
        title: String::new(),
    };
    before.compose(target, if es { "Publica la beta esta noche" } else { "Ship the beta tonight" });
    before.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let error = if es { "No se pudo contactar con el Mac: sin conexión." } else { "Could not reach the Mac: no connection." };
    before.on_msg(Msg::MessageSent { id: 1, result: Err((Delivery::Answered(Some(error.into())), error.into())) });
    drop(before);
    let mut after = tasks(lang);
    after.open_outbox(&home);
    after
}

#[test]
#[ignore = "writes the review pictures: make tui-shots"]
fn tui_shots() {
    let out = std::path::PathBuf::from(
        std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("run through Bazel: make tui-shots"),
    );
    for (lang, view_lang, name) in [
        (crate::i18n::Lang::Es, ViewLang::Es, "es"),
        (crate::i18n::Lang::En, ViewLang::En, "en"),
    ] {
        let es = lang == crate::i18n::Lang::Es;
        let changed = Outcome::changed(
            if es { "La PR #12 tiene commits nuevos" } else { "PR #12 has new commits" }.into(),
            if es {
                "Revisaste una versión anterior. Envíalo igualmente o abre la PR para ver qué cambió."
            } else {
                "You reviewed an older version. Send anyway, or open the PR to see what changed."
            }
            .into(),
            alondra_views::send_anyway(
                format!("merge:{CARD}@2~0123abcd"),
                if es { "Enviar igualmente" } else { "Send anyway" },
            ),
        );
        let shots = [
            ("1-pr-card", app_with_the_pr_card(lang)),
            ("2-merging", merge_sent(lang).0),
            ("3-refused", answered(lang, Outcome::refused(&Refusal::UpstreamPrOpen { number: 11 }, view_lang))),
            ("4-changed", answered(lang, changed)),
        ];
        let shots = shots.into_iter().chain([("5-tasks", tasks(lang)), ("6-usage", usage(lang, false)), ("7-usage-sheet", usage(lang, true)),
            ("10-merge-unanswered", merge_over_an_unanswered_message(lang, false)), ("11-merge-unanswered-asks", merge_over_an_unanswered_message(lang, true))]);
        for (shot, mut app) in shots {
            let html = page(&mut app);
            std::fs::write(out.join(format!("{shot}-{name}.html")), html).unwrap();
        }
        let mut delivery = delivery_with_specs(lang);
        std::fs::write(out.join(format!("16-delivery-specs-{name}.html")), themed_page(&mut delivery, DARK, TALL)).unwrap();
        std::fs::write(out.join(format!("16-delivery-specs-light-{name}.html")), themed_page(&mut delivery, LIGHT, TALL)).unwrap();
        let mut uncheckable = app_with_the_pr_card(lang);
        let mut card = view_fixture(if es { "card-pr-uncheckable-es-tui.json" } else { "card-pr-uncheckable-tui.json" });
        card["key"] = format!("card:{CARD}").into();
        uncheckable.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
        for (shot, fixture) in [("22-session-never-starts", "card-session-never-starts"), ("23-folder-unrecoverable", "card-folder-unrecoverable")] {
            let mut app = app_with_the_pr_card(lang);
            let mut card = view_fixture(&if es { format!("{fixture}-es-tui.json") } else { format!("{fixture}-tui.json") });
            card["key"] = format!("card:{CARD}").into();
            app.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
            std::fs::write(out.join(format!("{shot}-{name}.html")), page(&mut app)).unwrap();
            std::fs::write(out.join(format!("{shot}-light-{name}.html")), light_page(&mut app)).unwrap();
        }
        if es {
            for number in 1..=3 {
                let mut app = app_with_the_pr_card(lang);
                let mut home = view_fixture("home-tui.json");
                translate(&mut home, &SPANISH_HOME);
                app.on_msg(Msg::home(Ok(serde_json::from_value(home).unwrap())));
                app.reconcile();
                app.sel = Some(Key(CARD.into()));
                let mut card = view_fixture(&format!("card-stack-{number}-es-tui.json"));
                card["key"] = format!("card:{CARD}").into();
                app.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
                std::fs::write(out.join(format!("30-stack-card-{number}-light-{name}.html")), light_page(&mut app)).unwrap();
            }
        }
        let mut codex_cut = app_with_the_pr_card(lang);
        let mut card = view_fixture(if es { "card-codex-cut-es-tui.json" } else { "card-codex-cut-tui.json" });
        card["key"] = format!("card:{CARD}").into();
        codex_cut.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
        std::fs::write(out.join(format!("24-codex-cut-{name}.html")), page(&mut codex_cut)).unwrap();
        std::fs::write(out.join(format!("24-codex-cut-light-{name}.html")), light_page(&mut codex_cut)).unwrap();
        let mut joined = answered(lang, Outcome::refused(&Refusal::PrSuperseded, view_lang));
        let mut not_checked = answered(lang, Outcome::refused(&Refusal::PrNotCheckedYet, view_lang));
        for (shot, app) in [("13-pr-uncheckable", &mut uncheckable), ("14-joined-copy-refused", &mut joined), ("15-not-checked-yet-refused", &mut not_checked)] {
            std::fs::write(out.join(format!("{shot}-{name}.html")), page(app)).unwrap();
            std::fs::write(out.join(format!("{shot}-light-{name}.html")), light_page(app)).unwrap();
        }
        for (shot, reopened) in [("17-message-not-sent", false), ("18-message-draft-reopened", true)] {
            let mut app = message_not_sent(lang, reopened);
            std::fs::write(out.join(format!("{shot}-{name}.html")), page(&mut app)).unwrap();
            std::fs::write(out.join(format!("{shot}-light-{name}.html")), light_page(&mut app)).unwrap();
        }
        let mut restarted = message_after_restart(lang);
        std::fs::write(out.join(format!("19-message-after-restart-{name}.html")), page(&mut restarted)).unwrap();
        std::fs::write(out.join(format!("19-message-after-restart-light-{name}.html")), light_page(&mut restarted)).unwrap();
        let mut accounts = settings_accounts(lang);
        std::fs::write(out.join(format!("21-settings-accounts-{name}.html")), themed_page(&mut accounts, DARK, TALL)).unwrap();
        std::fs::write(out.join(format!("21-settings-accounts-light-{name}.html")), themed_page(&mut accounts, LIGHT, TALL)).unwrap();
        let mut limited = github_limited(lang);
        std::fs::write(out.join(format!("20-github-limit-{name}.html")), page(&mut limited)).unwrap();
        std::fs::write(out.join(format!("20-github-limit-light-{name}.html")), light_page(&mut limited)).unwrap();
        let html = page(&mut crash_report_refused(lang));
        std::fs::write(out.join(format!("12-crash-report-refused-{name}.html")), html).unwrap();
        let review = alondra_domain_model::Refusal::MergeBlocked { number: 12, blockers: vec![alondra_domain_model::MergeBlocker::ReviewRequired] };
        let html = page(&mut merge_waits(lang, &review));
        std::fs::write(out.join(format!("13-merge-waits-for-review-{name}.html")), html).unwrap();
        let html = page(&mut merge_waits(lang, &alondra_domain_model::Refusal::PrNotCheckedYet));
        std::fs::write(out.join(format!("14-merge-waits-for-identity-{name}.html")), html).unwrap();
        let html = page(&mut task_on_another_model(lang));
        std::fs::write(out.join(format!("9-task-model-{name}.html")), html).unwrap();
        let mut not_updated = task_with_a_failed_update(lang);
        std::fs::write(out.join(format!("31-task-update-failed-{name}.html")), page(&mut not_updated)).unwrap();
        std::fs::write(out.join(format!("31-task-update-failed-light-{name}.html")), light_page(&mut not_updated)).unwrap();
        let html = page(&mut task_in_stages(lang));
        std::fs::write(out.join(format!("15-task-stages-{name}.html")), html).unwrap();
        let unknown = alondra_views::unknown_outcome(alondra_views::action_outcome::UnknownReason::Interrupted, view_lang);
        let html = page(&mut answered(lang, unknown));
        std::fs::write(out.join(format!("8-outcome-unknown-{name}.html")), html).unwrap();
    }
}

/// Settings with its accounts, down to the switch that lets a task held by its account's limit go on with another account.
fn settings_accounts(lang: crate::i18n::Lang) -> App {
    crate::i18n::set_for_this_thread(lang);
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    let mut app = App::new(tx);
    app.screen = Screen::Inbox;
    app.on_key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::NONE));
    let fixture = if lang == crate::i18n::Lang::Es { "accounts-ios-es.json" } else { "accounts-ios.json" };
    app.on_msg(Msg::ViewCard { key: "accounts".into(), result: Ok(serde_json::from_value(view_fixture(fixture)).unwrap()) });
    app
}

/// The card of a final delivery as the daemon renders it: its summary first, then «Specs» with twenty-six scenarios folded.
fn delivery_with_specs(lang: crate::i18n::Lang) -> App {
    let suffix = if lang == crate::i18n::Lang::Es { "-es" } else { "" };
    crate::i18n::set_for_this_thread(lang);
    let (tx, _rx) = std::sync::mpsc::sync_channel(8);
    let mut app = App::new(tx);
    app.on_msg(Msg::home(Ok(serde_json::from_value(view_fixture(&format!("home-delivery-specs{suffix}-tui.json"))).unwrap())));
    app.reconcile();
    app.sel = Some(Key("i-3".into()));
    let card = view_fixture(&format!("card-delivery-specs{suffix}-tui.json"));
    app.on_msg(Msg::ViewCard { key: "card:i-3".into(), result: Ok(serde_json::from_value(card).unwrap()) });
    app
}

/// The PR card while GitHub requires a review before the PR can merge: no merge is offered and the card says why.
fn merge_waits(lang: crate::i18n::Lang, because: &alondra_domain_model::Refusal) -> App {
    let mut app = app_with_the_pr_card(lang);
    let mut card = view_fixture("card-pr.json");
    card["key"] = format!("card:{CARD}").into();
    if lang == crate::i18n::Lang::Es {
        in_spanish(&mut card["sections"]);
    }
    let waits = alondra_views::refusal_text(because, if lang == crate::i18n::Lang::Es { ViewLang::Es } else { ViewLang::En });
    let item = &mut card["sections"][0]["items"][0];
    let merge = item["actions"].as_array_mut().unwrap().iter_mut().find(|action| action["id"].as_str().is_some_and(|id| id.starts_with("merge:"))).unwrap();
    merge["enabled"] = false.into();
    merge["disabled_reason"] = waits.into();
    if *because == alondra_domain_model::Refusal::PrNotCheckedYet {
        item["more"] = serde_json::json!([]);
    }
    app.on_msg(Msg::ViewCard { key: format!("card:{CARD}"), result: Ok(serde_json::from_value(card).unwrap()) });
    app
}

fn task_on_another_model(lang: crate::i18n::Lang) -> App {
    let mut app = tasks(lang);
    let key = "task:t-651c38484cd2f34e74d5107ba05f7f15";
    app.view_navigation.push(key.into());
    let fixture = if lang == crate::i18n::Lang::Es { "task-model-es-tui.json" } else { "task-model-tui.json" };
    app.on_msg(Msg::ViewCard { key: key.into(), result: Ok(serde_json::from_value(view_fixture(fixture)).unwrap()) });
    app
}

fn task_with_a_failed_update(lang: crate::i18n::Lang) -> App {
    let mut app = tasks(lang);
    app.view_navigation.push("task:t".into());
    let fixture = if lang == crate::i18n::Lang::Es { "task-update-failed-es-tui.json" } else { "task-update-failed-tui.json" };
    app.on_msg(Msg::ViewCard { key: "task:t".into(), result: Ok(serde_json::from_value(view_fixture(fixture)).unwrap()) });
    app
}

fn task_in_stages(lang: crate::i18n::Lang) -> App {
    let mut app = tasks(lang);
    let key = "task:t-651c38484cd2f34e74d5107ba05f7f15";
    app.view_navigation.push(key.into());
    let fixture = if lang == crate::i18n::Lang::Es { "task-stages-es-tui.json" } else { "task-stages-tui.json" };
    app.on_msg(Msg::ViewCard { key: key.into(), result: Ok(serde_json::from_value(view_fixture(fixture)).unwrap()) });
    app
}

pub(super) const DARK: (&str, &str) = ("#16181d", "#d7dae0");
pub(super) const LIGHT: (&str, &str) = ("#fafafa", "#24292e");

fn page(app: &mut App) -> String {
    themed_page(app, DARK, HEIGHT)
}

/// The same screen in a terminal with a light profile: what the TUI leaves to the terminal's own
/// colours turns light, and its named colours stay.
fn light_page(app: &mut App) -> String {
    themed_page(app, LIGHT, HEIGHT)
}

pub(super) fn themed_page(app: &mut App, theme: (&str, &str), height: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(WIDTH, height);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    buffer_page(terminal.backend().buffer(), theme, "")
}

fn buffer_page(buffer: &ratatui::buffer::Buffer, (background, foreground): (&str, &str), overlay: &str) -> String {
    let mut rows = String::new();
    for y in 0..buffer.area.height {
        let mut run: Option<(String, String)> = None;
        let mut x = 0;
        while x < buffer.area.width {
            let cell = &buffer[(x, y)];
            let style = css(cell.fg, cell.bg, cell.modifier);
            let wide = super::md::str_width(cell.symbol()) == 2;
            x += if wide { 2 } else { 1 };
            let symbol = if wide {
                format!("<span style=\"display:inline-block;width:2ch\">{}</span>", escape(cell.symbol()))
            } else {
                escape(cell.symbol())
            };
            match &mut run {
                Some((current, text)) if *current == style => text.push_str(&symbol),
                _ => {
                    if let Some((style, text)) = run.take() {
                        rows.push_str(&format!("<span style=\"{style}\">{text}</span>"));
                    }
                    run = Some((style, symbol));
                }
            }
        }
        if let Some((style, text)) = run {
            rows.push_str(&format!("<span style=\"{style}\">{text}</span>"));
        }
        rows.push('\n');
    }
    format!(
        "<!doctype html><meta charset=\"utf-8\"><style>body{{margin:0;background:{background}}}\
         pre{{position:relative;margin:0;padding:12px;font:15px/1.25 Menlo,monospace;color:{foreground};background:{background}}}\
         img{{position:absolute;object-fit:contain;object-position:left top}}</style>\
         <pre>{rows}{overlay}</pre>"
    )
}

/// A cell the TUI fills with Kitty graphics holds the protocol's placeholder, which the terminal draws over with the image.
const KITTY_PLACEHOLDER: char = '\u{10EEEE}';

fn escape(symbol: &str) -> String {
    if symbol.contains(KITTY_PLACEHOLDER) {
        return " ".into();
    }
    symbol.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The rectangles of cells the TUI gave to Kitty graphics, top to bottom.
pub(super) fn image_cells(buffer: &ratatui::buffer::Buffer) -> Vec<ratatui::layout::Rect> {
    let shows = |x: u16, y: u16| buffer[(x, y)].symbol().contains(KITTY_PLACEHOLDER);
    let mut out: Vec<ratatui::layout::Rect> = vec![];
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            if !shows(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < buffer.area.width && shows(x, y) {
                x += 1;
            }
            match out.iter_mut().find(|r| r.x == start && r.width == x - start && r.bottom() == y) {
                Some(rect) => rect.height += 1,
                None => out.push(ratatui::layout::Rect::new(start, y, x - start, 1)),
            }
        }
    }
    out
}

/// Rows enough for the reader to show a delivery's eight captures, each up to 20 rows, one under the other.
const READER_TALL: u16 = 300;

/// The card of a final delivery whose pull request is open, opened in the reader of a terminal with the Kitty
/// protocol, with its eight captures downloaded: each capture is drawn on the cells the TUI gave it, as the
/// terminal draws Kitty graphics, and the page beside it holds the image files.
fn delivery_captures_pages(lang: crate::i18n::Lang, out: &std::path::Path) -> [(&'static str, String); 2] {
    let (buffer, attachments) = delivery_captures(lang, WIDTH);
    let source = super::parity::views_fixtures("delivery-captures");
    for name in &attachments {
        std::fs::copy(source.join(name), out.join(name)).unwrap();
    }
    let cells = image_cells(&buffer);
    let overlay: String = cells.iter().zip(&attachments).map(|(rect, name)| format!(
        "<img src=\"{name}\" style=\"left:calc(12px + {}ch);top:calc(12px + {}em);width:{}ch;height:{}em\">",
        rect.x, f32::from(rect.y) * 1.25, rect.width, f32::from(rect.height) * 1.25,
    )).collect();
    [("dark", buffer_page(&buffer, DARK, &overlay)), ("light", buffer_page(&buffer, LIGHT, &overlay))]
}

/// The reader on that card once its captures arrived, and the names of the captures in their order.
pub(super) fn delivery_captures(lang: crate::i18n::Lang, width: u16) -> (ratatui::buffer::Buffer, Vec<String>) {
    let suffix = if lang == crate::i18n::Lang::Es { "-es" } else { "" };
    let view: alondra_views::View = serde_json::from_value(view_fixture(&format!("card-pr-captures{suffix}-tui.json"))).unwrap();
    let attachments: Vec<(String, String)> = view.sections.iter().flat_map(|section| &section.items)
        .filter_map(|item| match item { alondra_views::Item::Card(card) => Some(card), _ => None })
        .flat_map(|card| card.attachments.iter().map(|attachment| (attachment.name.clone(), attachment.fetch.clone())))
        .collect();
    let mut app = super::screens::card_screen(view, lang);
    app.pictures.picker.as_mut().unwrap().set_protocol_type(ratatui_image::picker::ProtocolType::Kitty);
    app.open_reader();
    let backend = ratatui::backend::TestBackend::new(width, READER_TALL);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
    let source = super::parity::views_fixtures("delivery-captures");
    for (name, route) in &attachments {
        let load = app.pictures.loader();
        app.on_msg(Msg::File { route: route.clone(), result: Ok(load(std::fs::read(source.join(name)).unwrap())) });
    }
    terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    assert_eq!(image_cells(&buffer).len(), attachments.len(), "every capture is drawn in the reader of {width} columns in {lang:?}:\n{}", super::whole_text::Drawn::of(&buffer).text());
    (buffer, attachments.into_iter().map(|(name, _)| name).collect())
}

#[test]
#[ignore = "writes the review pictures: make tui-shots"]
fn tui_shots_delivery_captures() {
    let out = std::path::PathBuf::from(
        std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("run through Bazel: make tui-shots"),
    );
    for (lang, name) in [(crate::i18n::Lang::Es, "es"), (crate::i18n::Lang::En, "en")] {
        for (theme, html) in delivery_captures_pages(lang, &out) {
            std::fs::write(out.join(format!("delivery-captures-tui-{name}-{theme}.html")), html).unwrap();
        }
    }
}

fn css(fg: Color, bg: Color, modifier: Modifier) -> String {
    let (mut fg, mut bg) = (hex(fg), hex(bg));
    if modifier.contains(Modifier::REVERSED) {
        std::mem::swap(&mut fg, &mut bg);
        fg = fg.or(Some("#16181d".into()));
        bg = bg.or(Some("#d7dae0".into()));
    }
    let mut style = String::new();
    if let Some(fg) = fg {
        style.push_str(&format!("color:{fg};"));
    }
    if let Some(bg) = bg {
        style.push_str(&format!("background:{bg};"));
    }
    if modifier.contains(Modifier::BOLD) {
        style.push_str("font-weight:bold;");
    }
    if modifier.contains(Modifier::DIM) {
        style.push_str("opacity:.6;");
    }
    if modifier.contains(Modifier::ITALIC) {
        style.push_str("font-style:italic;");
    }
    if modifier.contains(Modifier::UNDERLINED) {
        style.push_str("text-decoration:underline;");
    }
    style
}

fn hex(color: Color) -> Option<String> {
    let named = match color {
        Color::Reset => return None,
        Color::Black => "#1d1f21",
        Color::Red => "#e06c75",
        Color::Green => "#98c379",
        Color::Yellow => "#e5c07b",
        Color::Blue => "#61afef",
        Color::Magenta => "#c678dd",
        Color::Cyan => "#56b6c2",
        Color::Gray => "#abb2bf",
        Color::DarkGray => "#5c6370",
        Color::LightRed => "#f28b82",
        Color::LightGreen => "#b5e08f",
        Color::LightYellow => "#f2d58c",
        Color::LightBlue => "#8cc4f5",
        Color::LightMagenta => "#dba6eb",
        Color::LightCyan => "#8fd6df",
        Color::White => "#f0f0f0",
        Color::Rgb(r, g, b) => return Some(format!("#{r:02x}{g:02x}{b:02x}")),
        Color::Indexed(index) => return Some(indexed(index)),
    };
    Some(named.into())
}

fn indexed(index: u8) -> String {
    match index {
        16..=231 => {
            let level = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
            let index = index - 16;
            format!("#{:02x}{:02x}{:02x}", level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        232..=255 => {
            let gray = 8 + (index - 232) * 10;
            format!("#{gray:02x}{gray:02x}{gray:02x}")
        }
        _ => "#abb2bf".into(),
    }
}

