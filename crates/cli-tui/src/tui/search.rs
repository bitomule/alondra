// implements: tui-task-lists
//! Search in Tasks: from three letters on, the left list holds only the results, and closing the
//! search leaves the marked task selected where the Tasks list has it.

use alondra_domain_model::TaskId;
use alondra_view_model::{Link, Notice, Tone, View};
use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Key, TextInput, view_render};

const MIN_LETTERS: usize = 3;

pub struct Search {
    pub input: TextInput,
    /// The key of the newest search asked.
    asked: Option<String>,
    /// Whether its answer is still on its way.
    pending: bool,
    /// The results on screen, and the key they answer.
    results: Option<(String, View)>,
    refused: bool,
    /// Where the cursor was before searching.
    back: Option<Key>,
}

impl Search {
    pub fn query(&self) -> String {
        self.input.text().trim().to_lowercase()
    }

    /// The view that answers what is typed; none under three letters, which search nothing.
    fn key(&self) -> Option<String> {
        let query = self.query();
        (query.chars().count() >= MIN_LETTERS).then(|| {
            format!("search?{}", url::form_urlencoded::Serializer::new(String::new()).append_pair("q", &query).finish())
        })
    }

    /// What the search line says while nothing is searched.
    pub fn waiting_for_letters(&self) -> Option<&'static str> {
        self.key().is_none().then(|| tr!("Type at least 3 letters to search", "Escribe al menos 3 letras para buscar"))
    }

    pub fn shown_key(&self) -> Option<&str> {
        self.results.as_ref().map(|(key, _)| key.as_str())
    }
}

impl App {
    pub(super) fn open_search(&mut self) {
        self.kept_detail = None;
        self.focus = super::Pane::List;
        self.leave_pages_loading();
        self.search = Some(Search { input: TextInput::default(), asked: None, pending: false, results: None, refused: false, back: self.sel.clone() });
    }

    /// The list a search replaces the Tasks list with, from three letters on.
    pub(super) fn search_list(&self) -> Option<View> {
        let search = self.search.as_ref().filter(|_| self.screen == super::Screen::Tasks)?;
        search.key()?;
        if let Some((_, view)) = &search.results {
            return Some(view.clone());
        }
        let home = self.home_view.as_ref()?;
        let text = if search.refused { "" } else { tr!("Searching…", "Buscando…") };
        Some(View {
            view: "search".into(),
            key: "search".into(),
            sections: vec![],
            empty: Some(Notice { text: text.into(), tone: Tone::Neutral, action: None }),
            notices: vec![],
            ..home.clone()
        })
    }

    pub fn search_key(&mut self, k: KeyEvent) {
        if self.search.is_none() {
            return;
        }
        match k.code {
            KeyCode::Esc | KeyCode::Enter => self.close_search(),
            KeyCode::Down => self.walk_results(1),
            KeyCode::Up => self.walk_results(-1),
            KeyCode::Tab | KeyCode::BackTab => {}
            _ => self.type_in_search(|input| {
                input.handle(k);
            }),
        }
    }

    pub(super) fn type_in_search(&mut self, edit: impl FnOnce(&mut TextInput)) {
        let Some(search) = self.search.as_mut() else { return };
        let before = search.query();
        edit(&mut search.input);
        if search.query() == before {
            return;
        }
        search.asked = search.key();
        (search.pending, search.refused) = (false, false);
        match search.asked.clone() {
            Some(key) => {
                self.refused.ask_again(&key);
                self.ask_search();
            }
            None => {
                search.results = None;
                self.sel = search.back.clone();
                self.reconcile();
            }
        }
    }

    /// Asks for what is typed until it is answered, as the data and the connection come back, but
    /// never again once the daemon refused it.
    pub(super) fn ask_search(&mut self) {
        let Some(search) = self.search.as_mut() else { return };
        let Some(key) = search.asked.clone() else { return };
        if search.pending || search.shown_key() == Some(&key) || self.refused.refused(&key) {
            return;
        }
        search.pending = true;
        self.request_view(key);
    }

    fn walk_results(&mut self, step: isize) {
        if self.search_list().is_some() {
            self.select_row(self.sel_idx as isize + step);
        }
    }

    pub(super) fn search_answered(&mut self, key: &str, result: Result<View, String>) {
        let Some(search) = self.search.as_mut().filter(|search| search.asked.as_deref() == Some(key)) else { return };
        search.pending = false;
        if self.card_view_asked.as_deref() == Some(key) {
            self.card_view_asked = None;
        }
        match result {
            Ok(view) => {
                let again = search.shown_key() == Some(key);
                search.results = Some((key.to_owned(), view));
                if again {
                    self.reconcile();
                } else {
                    self.sel = self.inbox_keys().first().cloned();
                    self.select_row(0);
                }
            }
            Err(error) => {
                search.results = None;
                search.refused = true;
                self.refused.remember(key);
                self.sel = None;
                self.fail(error);
                self.reconcile();
            }
        }
    }

    fn close_search(&mut self) {
        let Some(search) = self.search.take() else { return };
        let marked = search.key().and(search.results.as_ref()).and_then(|(_, view)| {
            let selected = self.sel.as_ref()?;
            view_render::rows(view).into_iter().find(|(row, _)| row.id == selected.0).and_then(|(row, _)| {
                let Some(Link::View { key }) = &row.link else { return None };
                Some((TaskId::from(key.strip_prefix("task:")?), row.listed_in.clone()))
            })
        });
        self.sel = search.back;
        self.card_view = None;
        self.card_view_asked = None;
        self.reconcile();
        let Some((task, listed_in)) = marked else { return };
        let detail = format!("task:{task}");
        match listed_in.as_deref() {
            Some("active") if self.select_task(&task) => {}
            Some(group) if group != "active" => {
                self.kept_detail = Some(detail);
                self.reveal_in_group(group, task);
            }
            _ => self.kept_detail = Some(detail),
        }
        self.load_selected_view();
        self.sync_open_views();
    }
}
