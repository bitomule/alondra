// implements: settings-screen/models-and-prices
use crate::{Client, Item, Lang, LiveSnapshot, RenderContext, Row, Section, Trailing, Transport, View, action_id::{ActionId, Verb}};
use alondra_core::model_prices::{PriceSource, UserModels};
use alondra_domain_model::{DomainState, ReadSnapshot};
use alondra_view_model::models::{Change, CheckOutcome, ModelChange, ModelsSnapshot, PriceRow};
use std::sync::Arc;

/// 23 December 2026 at noon, UTC.
const DECEMBER_23: i64 = 1_798_027_200_000;

fn screen(models: ModelsSnapshot, client: Client, lang: Lang) -> View {
    let read = ReadSnapshot::build(Arc::new(DomainState::new("epoch")));
    let live = LiveSnapshot { model_prices: Some(models), ..Default::default() };
    crate::build("model_prices", RenderContext {
        domain: read.state(), index: read.index(), live: &live, client, lang, transport: Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap()
}

fn models() -> ModelsSnapshot {
    ModelsSnapshot { automatic: true, ..Default::default() }
}

fn priced(name: &str, price: Option<(f64, f64, PriceSource)>) -> PriceRow {
    PriceRow { id: format!("codex/{name}"), name: name.into(), price }
}

fn section<'a>(view: &'a View, id: &str) -> &'a Section {
    view.sections.iter().find(|section| section.id == id).unwrap()
}

fn rows(section: &Section) -> Vec<&Row> {
    section.items.iter().filter_map(|item| if let Item::Row(row) = item { Some(row) } else { None }).collect()
}

fn notices(section: &Section) -> Vec<&str> {
    section.items.iter().filter_map(|item| if let Item::Notice(notice) = item { Some(notice.text.as_str()) } else { None }).collect()
}

// spec: settings-screen/models-and-prices/price-and-its-source [unit]
#[test]
fn each_model_says_its_price_and_where_it_comes_from() {
    for (source, english, spanish) in [
        (PriceSource::Yours, "your price", "tu precio"),
        (PriceSource::Corrected, "corrected by Alondra", "corregido por Alondra"),
        (PriceSource::Litellm, "LiteLLM", "LiteLLM"),
        (PriceSource::Shipped, "included in Alondra", "incluido en Alondra"),
    ] {
        for (lang, said) in [
            (Lang::En, format!("$4.00 in · $20.00 out · {english}")),
            (Lang::Es, format!("4,00 $ entrada · 20,00 $ salida · {spanish}")),
        ] {
            let view = screen(ModelsSnapshot { rows: vec![priced("Opus 5.6", Some((4.0, 20.0, source)))], ..models() }, Client::Ios, lang);
            let row = rows(section(&view, "prices"))[0];
            assert_eq!((row.title.as_str(), row.subtitle.as_deref()), ("Opus 5.6", Some(said.as_str())));
        }
    }
}

// spec: settings-screen/models-and-prices/row-with-no-price [unit]
#[test]
fn a_model_with_no_price_says_so_in_its_row() {
    for (lang, said) in [(Lang::En, "No price"), (Lang::Es, "Sin precio")] {
        let view = screen(ModelsSnapshot { rows: vec![priced("GPT-9 Nova", None)], ..models() }, Client::Tui, lang);
        assert_eq!(rows(section(&view, "prices"))[0].subtitle.as_deref(), Some(said));
    }
}

// spec: settings-screen/models-and-prices/says-what-the-prices-are-for [unit]
#[test]
fn the_list_says_its_unit_and_how_to_change_a_price() {
    for (lang, heading, claude) in [
        (Lang::En, "Prices per million tokens", "Claude tasks keep the cost Claude Code gives"),
        (Lang::Es, "Precios por millón de tokens", "Las tareas de Claude conservan el coste que da Claude Code"),
    ] {
        let view = screen(models(), Client::Mac, lang);
        let prices = section(&view, "prices");
        assert_eq!(prices.title.as_deref(), Some(heading));
        let footer = notices(prices)[0];
        assert!(footer.starts_with(claude) && footer.ends_with("~/.alondra/models.toml"), "{footer}");
    }
}

// spec: settings-screen/models-and-prices/what-changed [unit]
#[test]
fn what_an_update_changed_is_listed_with_its_day() {
    for (change, text) in [
        (ModelChange::New { name: "GPT-9 Nova".into(), input: 2.0, output: 10.0 }, "GPT-9 Nova: nuevo, 2,00 $ entrada · 10,00 $ salida"),
        (ModelChange::Price { name: "Opus 5.6".into(), from: [4.0, 20.0], to: [3.0, 15.0] }, "Opus 5.6: de 4,00 $ y 20,00 $ a 3,00 $ y 15,00 $"),
        (ModelChange::Renamed { from: "Nova 9".into(), to: "Nova Nine".into() }, "Nova 9 se llama ahora Nova Nine"),
    ] {
        let view = screen(ModelsSnapshot { changes: vec![Change { at: DECEMBER_23, change }], ..models() }, Client::Ios, Lang::Es);
        let changes = section(&view, "changes");
        assert_eq!(changes.title.as_deref(), Some("Cambios recientes"));
        let row = rows(changes)[0];
        assert_eq!((row.title.as_str(), row.trailing.as_ref()), (text, Some(&Trailing::Text { text: "23 dic".into() })));
    }
    let empty = screen(models(), Client::Ios, Lang::En);
    assert_eq!(notices(section(&empty, "changes")), ["Nothing has changed yet"]);
}

// spec: settings-screen/models-and-prices/your-price-is-wrong [unit]
#[test]
fn a_mistake_in_the_users_file_is_said() {
    for (file, said) in [
        ("[prices.\"codex/gpt-6.1-sol\"]\ninput = -1\noutput = 8\n", "Tu precio de GPT-6.1 Sol no vale: input tiene que ser mayor que 0"),
        ("[prices.\"codex/gpt-6.1-sol\"]\ninput = 1\n", "Tu precio de GPT-6.1 Sol no vale: falta output"),
        ("not = = toml\n", "No se puede leer models.toml: se usan los demás precios"),
    ] {
        let user = UserModels::parse(file);
        assert!(user.prices.is_empty());
        let view = screen(ModelsSnapshot { mistakes: user.mistakes, ..models() }, Client::Ios, Lang::Es);
        assert_eq!(view.title.as_deref(), Some("Modelos y precios"));
        assert_eq!(notices(section(&view, "update")), [said]);
    }
}

// spec: settings-screen/models-and-prices/update-now [unit]
#[test]
fn updating_now_says_how_it_ended() {
    let check = |models: ModelsSnapshot| {
        let view = screen(models, Client::Ios, Lang::En);
        let row = rows(section(&view, "update")).into_iter().find(|row| row.id == "check").unwrap().clone();
        (row.subtitle.unwrap(), row.actions[0].label.clone())
    };
    assert_eq!(check(ModelsSnapshot { checking: true, ..models() }).1, "Updating…");
    for (outcome, said) in [
        (CheckOutcome::Updated, "Updated just now"),
        (CheckOutcome::UpToDate, "Up to date, checked just now"),
        (CheckOutcome::NoConnection, "Couldn't update: no connection. The last good copy is still in use."),
        (CheckOutcome::Server(500), "Couldn't update: GitHub answered 500. The last good copy is still in use."),
        (CheckOutcome::Unreadable, "The published catalog can't be read. The last good copy is still in use."),
        (CheckOutcome::TooLarge, "The published catalog is too large. The last good copy is still in use."),
        (CheckOutcome::Older, "The published catalog is older than this one. The last good copy is still in use."),
        (CheckOutcome::NeedsNewer, "The published catalog needs a newer Alondra. The last good copy is still in use."),
    ] {
        let ended = ModelsSnapshot { outcome: Some(outcome), checked_minutes_ago: Some(0), ..models() };
        assert_eq!(check(ended), (said.to_owned(), "Update now".to_owned()));
    }
}

// spec: settings-screen/models-and-prices/from-an-iphone [unit]
#[test]
fn the_iphone_sends_only_the_action_and_the_position_of_the_switch() {
    for (automatic, position) in [(true, "off"), (false, "on")] {
        let view = screen(ModelsSnapshot { automatic, ..models() }, Client::Ios, Lang::En);
        let sent: Vec<_> = rows(section(&view, "update")).into_iter().flat_map(|row| &row.actions).map(|action| {
            assert!(action.link.is_none(), "{action:?}");
            let id = ActionId::parse(&action.id).unwrap();
            (id.verb, id.subject, action.option_id.clone())
        }).collect();
        assert_eq!(sent, [
            (Verb::ModelsAutomatic, "view".to_owned(), Some(position.to_owned())),
            (Verb::ModelsCheck, "view".to_owned(), None),
        ]);
    }
}
