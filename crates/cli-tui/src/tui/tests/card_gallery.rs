//! Every Done, Problem and Permission card of the catalog the daemon keeps in
//! `fixtures/views/card-catalog`, opened in the reader and saved as an HTML page in a dark and a
//! light terminal: `tools/card_gallery.py` turns the pages into the gallery's sheets.

use super::parity::views_fixtures;
use super::shots::{DARK, LIGHT, themed_page};
use super::*;

const HEIGHT: u16 = 40;

fn catalog(lang: &str) -> Vec<(String, ViewDocument)> {
    let path = views_fixtures("card-catalog").join(format!("card-catalog-tui-{lang}.json"));
    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    entries
        .into_iter()
        .map(|entry| {
            let name = entry["name"].as_str().unwrap().to_owned();
            (name, serde_json::from_value(entry["view"].clone()).unwrap())
        })
        .collect()
}

fn reader(view: ViewDocument) -> App {
    let (tx, _rx) = std::sync::mpsc::sync_channel(64);
    let mut app = App::new(tx);
    app.view_navigation.push(view.key.clone());
    app.card_view = Some(view);
    app.open_reader();
    app
}

// spec: card-reading/gallery/captures-in-three-clients
#[test]
#[ignore = "writes the gallery's pages: python3 tools/card_gallery.py tui"]
fn card_gallery() {
    let out = std::path::PathBuf::from(
        std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("run through Bazel"),
    );
    for (lang, name) in [(crate::i18n::Lang::En, "en"), (crate::i18n::Lang::Es, "es")] {
        crate::i18n::set_for_this_thread(lang);
        for (index, (card, view)) in catalog(name).into_iter().enumerate() {
            for (theme, colors) in [("dark", DARK), ("light", LIGHT)] {
                let page = themed_page(&mut reader(view.clone()), colors, HEIGHT);
                std::fs::write(out.join(format!("{name}-{theme}-{index:02}-{card}.html")), page).unwrap();
            }
        }
    }
}
