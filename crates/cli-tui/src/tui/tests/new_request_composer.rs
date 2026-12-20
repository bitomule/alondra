//! The new request composer in the terminal, the suite of the component `new-request-composer`.
use super::screens::{app_on, build};
use super::*;
use alondra_domain_model::DomainState;
use alondra_views::{self as views, Client, Lang, LiveSnapshot, RenderContext, Transport};
use serde_json::{Value, json};

/// The composer's rows, from the form the daemon builds for the terminal in `lang`, once `change`
/// set what the user picked.
fn composer_rows(lang: Lang, change: impl FnOnce(&mut work::OptionsForm)) -> Vec<(String, String)> {
    crate::i18n::set_for_this_thread(match lang {
        Lang::Es => crate::i18n::Lang::Es,
        Lang::En => crate::i18n::Lang::En,
    });
    let domain = DomainState::new("composer");
    let live = LiveSnapshot { options: alondra_core::options::OptionsFile::default().catalog(None), ..LiveSnapshot::default() };
    let view = views::build("new_request", RenderContext { domain: &domain, index: &alondra_domain_model::ReadIndex::build(&domain), live: &live,
        client: Client::Tui, lang, transport: Transport::Loopback, cursor: "c", rendered_at: "" }).unwrap();
    let mut form = work::OptionsForm::new("new_request");
    form.loaded(&view);
    change(&mut form);
    form.rows_shown().into_iter().map(|(label, value, _)| (label, value)).collect()
}

fn value_of(rows: &[(String, String)], label: &str) -> String {
    rows.iter().find(|(name, _)| name == label).unwrap_or_else(|| panic!("{label} in {rows:?}")).1.clone()
}

// spec: new-request-composer/labels/pr-handling [unit]
#[test]
fn the_field_for_pull_requests_is_in_the_users_language() {
    for (lang, choice, shown) in [
        (Lang::Es, "review", "Revisar cada una"),
        (Lang::Es, "auto_merge", "Merge automático"),
        (Lang::En, "review", "Review each one"),
        (Lang::En, "auto_merge", "Auto-merge"),
    ] {
        let rows = composer_rows(lang, |form| { form.values.insert("pr".into(), Value::String(choice.into())); });
        assert_eq!(value_of(&rows, "PRs"), shown);
    }
}

// spec: new-request-composer/labels/empty-field-agrees [unit]
#[test]
fn an_empty_field_agrees_with_its_name() {
    for (lang, field, shown) in [
        (Lang::Es, "Proyecto", "ninguno"),
        (Lang::Es, "Incidencia", "ninguna"),
        (Lang::En, "Project", "none"),
        (Lang::En, "Issue", "none"),
    ] {
        let rows = composer_rows(lang, |form| {
            form.values.remove("project");
            form.values.insert("issue".into(), json!(""));
        });
        assert_eq!(value_of(&rows, field), shown);
    }
}

#[test]
fn the_composers_footer_calls_an_issue_by_its_spanish_name() {
    let domain = DomainState::new("composer");
    let mut app = app_on(Screen::Tasks, build(&domain, &LiveSnapshot::default(), "tasks"));
    app.compose(Target::Form { view: "new_request".into() }, "");
    let footer = |app: &App| draw::footer_keys(app).into_iter().map(|(_, label)| label).collect::<Vec<_>>();
    assert!(footer(&app).contains(&"proyecto, incidencia y opciones".to_owned()), "{:?}", footer(&app));
    app.composer.as_mut().and_then(|composer| composer.form.as_mut()).unwrap().focus = Some(0);
    let labels = footer(&app);
    assert!(labels.contains(&"incidencia".to_owned()) && labels.contains(&"quita la incidencia".to_owned()), "{labels:?}");
}

const BOUNDARY: &str = include_str!("../../../../../specs/new-request-composer/boundary.toml");

// spec: new-request-composer/boundary/depends-on-no-component [unit]
#[test]
fn the_composer_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
