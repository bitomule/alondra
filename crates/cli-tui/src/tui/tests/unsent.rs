use super::*;

const TEXT: &str = "Ship the fix tonight";

fn app() -> App {
    crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
    let (tx, _rx) = std::sync::mpsc::sync_channel(64);
    App::new(tx)
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn to_orchestrator() -> Target {
    Target::Message {
        key: None,
        message: ops::Message::to(None, ops::MessageKind::Message, String::new()),
        name: "the orchestrator".into(),
        title: String::new(),
    }
}

/// Writes `TEXT` to the orchestrator and sends it; the id the outbox gave it.
fn sent(app: &mut App) -> u64 {
    app.compose(to_orchestrator(), TEXT);
    press(app, KeyCode::Enter);
    assert!(app.composer.is_none());
    1
}

fn texts(app: &App) -> Vec<String> {
    app.posted.borrow().iter().map(|(_, body)| body["text"].as_str().unwrap_or_default().to_owned()).collect()
}

fn failed(app: &mut App, id: u64, delivery: Delivery, error: &str) {
    app.on_msg(Msg::MessageSent { id, result: Err((delivery, error.into())) });
}

#[test]
fn a_message_the_mac_refused_comes_back_as_a_draft_with_the_whole_error() {
    let mut app = app();
    let id = sent(&mut app);
    let error = "Mac refused the request: the orchestrator is restarting and takes no messages for a moment, try again";
    failed(&mut app, id, Delivery::Answered(Some(error.into())), error);
    let modal = app.modal.as_ref().expect("the user is told, and nothing is lost");
    assert_eq!(modal.title, "Your message to the orchestrator was not sent");
    assert!(modal.body.contains(error), "the whole error, not a flash that fades: {}", modal.body);
    press(&mut app, KeyCode::Enter);
    let composer = app.composer.as_ref().expect("the draft opens as it was written");
    assert_eq!(composer.input.text(), TEXT);
    press(&mut app, KeyCode::Enter);
    assert_eq!(texts(&app), [TEXT, TEXT], "sent again from the draft");
}

#[test]
fn a_message_that_never_left_is_sent_again_on_its_own_without_bothering_the_user() {
    let mut app = app();
    let id = sent(&mut app);
    failed(&mut app, id, Delivery::Unsent, "the Mac is not on this network");
    assert!(app.modal.is_none() && app.deferred_modal.is_none());
    assert!(!app.flash.as_ref().is_some_and(|flash| flash.kind == FlashKind::Error));
    assert_eq!(texts(&app), [TEXT]);
    app.tick_answers(now_millis() + 1_500);
    assert_eq!(texts(&app), [TEXT, TEXT]);
    app.on_msg(Msg::MessageSent { id, result: Ok("Sent to the orchestrator".into()) });
    assert!(app.unsent.get(id).is_none(), "confirmed: it leaves the outbox");
    app.tick_answers(now_millis() + 60_000);
    assert_eq!(texts(&app).len(), 2);
}

#[test]
fn a_message_still_unsent_after_a_while_comes_back_as_a_draft() {
    let mut app = app();
    let message = ops::Message::to(None, ops::MessageKind::Message, TEXT.into());
    let draft = unsent::Draft::new(None, message, "the orchestrator".into(), String::new(), vec![], "Sent".into(), now_millis() - unsent::SILENT_MS);
    app.message(draft);
    failed(&mut app, 1, Delivery::Unsent, "the Mac is not on this network");
    assert!(app.modal.as_ref().is_some_and(|modal| modal.body.contains("the Mac is not on this network")));
}

#[test]
fn a_message_that_may_have_arrived_says_so_before_it_is_sent_again() {
    let mut app = app();
    let id = sent(&mut app);
    failed(&mut app, id, Delivery::Unanswered, "the Mac stopped answering mid-request");
    let modal = app.modal.as_ref().unwrap();
    assert_eq!(modal.title, "Your message to the orchestrator may not have arrived");
    assert!(modal.body.contains("Check whether it arrived"), "{}", modal.body);
    assert_eq!(texts(&app), [TEXT], "never sent twice on its own: it may have run");
}

#[test]
fn escape_discards_the_draft_and_a_draft_waits_while_the_user_writes() {
    let mut app = app();
    let id = sent(&mut app);
    app.compose(to_orchestrator(), "something else");
    failed(&mut app, id, Delivery::Answered(None), "refused");
    assert!(app.modal.is_none() && app.deferred_modal.is_some(), "what the user is writing is not interrupted");
    app.composer = None;
    app.modal = app.deferred_modal.take();
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none() && app.composer.is_none());
    assert!(app.unsent.get(id).is_none());
}

#[test]
fn the_error_and_the_kept_text_are_drawn_on_rows_of_their_own() {
    let mut app = app();
    let id = sent(&mut app);
    failed(&mut app, id, Delivery::Answered(None), "the Mac refused it");
    let backend = ratatui::backend::TestBackend::new(120, 34);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
    let cells: Vec<&str> = terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect();
    let rows: Vec<String> = cells.chunks(120).map(|row| row.concat()).collect();
    let error = rows.iter().position(|row| row.contains("the Mac refused it")).expect("the error is drawn");
    let kept = rows.iter().position(|row| row.contains("Your text is kept")).expect("the kept text is drawn");
    assert!(!rows[error].contains("Your text is kept"));
    assert_eq!(kept, error + 2, "a blank row between them");
}
