// implements: tui-task-lists
//! The pages of a folded group of the Tasks list: the first when it is opened, and the next ones as
//! the cursor reaches them.

use std::time::Duration;

use alondra_domain_model::TaskId;
use alondra_view_model::{Item, Link, Row, Section, View};

use super::{App, Key, Msg, view_render};
use crate::client::Client;

/// How far a group is loaded before its rows replace the ones on screen.
pub(super) enum Goal {
    Pages(usize),
    All,
    Task(TaskId),
}

/// Where the cursor goes once the pages are in.
pub(super) enum Then {
    Stay,
    Below(Key),
    Last,
    Task(TaskId),
}

pub(super) struct Load {
    asked: String,
    staged: Option<Section>,
    pages: usize,
    goal: Goal,
    then: Then,
    /// Whether the list changed while this load was on its way, so its rows are read again.
    outdated: bool,
}

/// One group's rows as loaded: the section the daemon sent, with the rows of every page loaded.
pub(super) struct Loaded {
    pub section: Section,
    pub pages: usize,
}

fn prefix(id: &str) -> String {
    format!("tasks?section={id}&")
}

/// The deepest row under `rows` that opens `task`, with the rows above it.
fn path_to(rows: &[&Row], task: &TaskId) -> Option<Vec<String>> {
    let key = format!("task:{task}");
    rows.iter().find_map(|row| {
        let below: Vec<&Row> = row.children.iter().collect();
        match path_to(&below, task) {
            Some(mut path) => {
                path.insert(0, row.id.clone());
                Some(path)
            }
            None => matches!(&row.link, Some(Link::View { key: link }) if *link == key).then(|| vec![row.id.clone()]),
        }
    })
}

fn rows_of<'a>(sections: impl IntoIterator<Item = &'a Section>) -> Vec<&'a Row> {
    sections.into_iter().flat_map(|section| &section.items)
        .filter_map(|item| match item { Item::Row(row) => Some(row), _ => None })
        .collect()
}

impl App {
    /// Asks for the rows of a folded section of the list on screen, as many pages as it already had.
    pub(super) fn load_section(&mut self, id: &str) {
        if let Some(load) = self.loading_pages.get_mut(id) {
            load.outdated = true;
            return;
        }
        let pages = self.section_pages.get(id).map_or(1, |loaded| loaded.pages);
        let Some(key) = self.first_page_key(id) else {
            self.section_pages.remove(id);
            return;
        };
        self.fetch_page(id, Load { asked: key, staged: None, pages: 0, goal: Goal::Pages(pages), then: Then::Stay, outdated: false });
    }

    fn first_page_key(&self, id: &str) -> Option<String> {
        self.home_view.as_ref()?.sections.iter().find(|section| section.id == id)
            .filter(|section| section.collapsed && section.items.is_empty())
            .and_then(|section| section.more.as_ref())
            .map(|more| more.key.clone())
    }

    /// Loads a group on past what it holds, or from its first page when it holds none.
    fn load_further(&mut self, id: &str, goal: Goal, then: Then) {
        if let Some(load) = self.loading_pages.get_mut(id) {
            (load.goal, load.then) = (goal, then);
            return;
        }
        let load = match self.section_pages.get(id) {
            Some(loaded) => {
                let Some(more) = &loaded.section.more else { return };
                Load { asked: more.key.clone(), staged: Some(loaded.section.clone()), pages: loaded.pages, goal, then, outdated: false }
            }
            None => {
                let Some(key) = self.first_page_key(id) else { return };
                Load { asked: key, staged: None, pages: 0, goal, then, outdated: false }
            }
        };
        self.fetch_page(id, load);
    }

    fn fetch_page(&mut self, id: &str, load: Load) {
        if self.refused.refused(&load.asked) {
            self.loading_pages.remove(id);
            return;
        }
        let (key, section) = (load.asked.clone(), id.to_owned());
        self.loading_pages.insert(id.to_owned(), load);
        self.asked(&key);
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, Duration::from_secs(25))
                .views(&key, None)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::ViewSection { section, key, result });
        });
    }

    pub(super) fn page_arrived(&mut self, id: String, key: String, result: Result<View, String>) {
        let Some(load) = self.loading_pages.get(&id) else {
            if let Ok(view) = result
                && key.ends_with("&after=0")
                && let Some(section) = view.sections.into_iter().find(|part| part.id == id)
            {
                self.section_pages.insert(id, Loaded { section, pages: 1 });
                self.reconcile();
            }
            return;
        };
        if load.asked != key {
            return;
        }
        let Some(mut load) = self.loading_pages.remove(&id) else { return };
        let page = match result {
            Ok(view) => view.sections.into_iter().find(|part| part.id == id),
            Err(error) => {
                self.refused.remember(&key);
                self.fail(error);
                return;
            }
        };
        let Some(page) = page else { return };
        let staged = match load.staged.take() {
            Some(mut staged) => {
                staged.items.extend(page.items);
                (staged.more, staged.count) = (page.more, page.count);
                staged
            }
            None => page,
        };
        load.pages += 1;
        let reached = match &load.goal {
            Goal::Pages(pages) => load.pages >= *pages,
            Goal::All => false,
            Goal::Task(task) => path_to(&rows_of([&staged]), task).is_some(),
        };
        match staged.more.as_ref().filter(|_| !reached).map(|more| more.key.clone()) {
            Some(next) => {
                load.asked = next;
                load.staged = Some(staged);
                self.fetch_page(&id, load);
            }
            None => {
                self.section_pages.insert(id.clone(), Loaded { section: staged, pages: load.pages });
                self.reconcile();
                self.arrive(load.then);
                if load.outdated {
                    self.load_section(&id);
                }
            }
        }
    }

    fn arrive(&mut self, then: Then) {
        match then {
            Then::Stay => {}
            Then::Below(from) => {
                let keys = self.inbox_keys();
                if let Some(at) = keys.iter().position(|key| *key == from) {
                    self.select_row(at as isize + 1);
                }
            }
            Then::Last => self.select_row(isize::MAX),
            Then::Task(task) => {
                self.select_task(&task);
            }
        }
    }

    pub(super) fn select_row(&mut self, to: isize) {
        self.move_inbox(to);
        self.load_selected_view();
        self.sync_open_views();
    }

    /// Marks the row of `task` in the list, unfolding the rows above it; false when no row shows it.
    pub(super) fn select_task(&mut self, task: &TaskId) -> bool {
        let Some(path) = self.shown_home().and_then(|home| {
            path_to(&rows_of(home.sections.iter().filter(|section| !view_render::folded(&home, section, &self.open_sections))), task)
        }) else {
            return false;
        };
        let Some((row, above)) = path.split_last() else { return false };
        self.open_rows.extend(above.iter().cloned());
        let Some(at) = self.inbox_keys().iter().position(|key| key.0 == *row) else { return false };
        self.select_row(at as isize);
        true
    }

    /// Opens a group the way its header does and marks `task` in it, loading its pages until it shows.
    pub(super) fn reveal_in_group(&mut self, id: &str, task: TaskId) {
        self.open_sections.insert(id.to_owned());
        self.refused.ask_again_under(&prefix(id));
        if !self.select_task(&task) {
            self.load_further(id, Goal::Task(task.clone()), Then::Task(task));
        }
    }

    pub(super) fn group_opened(&mut self, id: &str) {
        self.refused.ask_again_under(&prefix(id));
        if !self.section_pages.contains_key(id) {
            self.load_section(id);
        }
    }

    /// ↓ on the last loaded row of an open group with pages left loads the next one and moves into it.
    pub(super) fn down_into_next_page(&mut self) -> bool {
        let Some(selected) = self.sel.clone() else { return false };
        let Some(id) = self.shown_home().and_then(|home| {
            home.sections.iter().find(|section| {
                self.open_sections.contains(&section.id) && section.more.is_some() && self.section_pages.contains_key(&section.id)
                    && self.last_key_of(&home, section).is_some_and(|last| last == selected.0)
            }).map(|section| section.id.clone())
        }) else {
            return false;
        };
        let pages = self.section_pages.get(&id).map_or(1, |loaded| loaded.pages);
        self.refused.ask_again_under(&prefix(&id));
        self.load_further(&id, Goal::Pages(pages + 1), Then::Below(selected));
        true
    }

    /// G marks the last row of the list, loading first the pages left in the open group it belongs to.
    pub(super) fn bottom_after_pages(&mut self) -> bool {
        let Some(id) = self.shown_home().and_then(|home| {
            let last = home.sections.iter().rev().find(|section| self.last_key_of(&home, section).is_some())?;
            (self.open_sections.contains(&last.id) && last.collapsed && last.items.len() + usize::from(last.more.is_some()) > 0
                && (self.loading_pages.contains_key(&last.id) || self.section_pages.contains_key(&last.id) && last.more.is_some()))
                .then(|| last.id.clone())
        }) else {
            return false;
        };
        self.refused.ask_again_under(&prefix(&id));
        self.load_further(&id, Goal::All, Then::Last);
        true
    }

    fn last_key_of(&self, home: &View, section: &Section) -> Option<String> {
        let alone = View { sections: vec![section.clone()], ..home.clone() };
        view_render::entries(&alone, &self.open_sections, &self.open_rows).pop().map(|(key, _, _)| key)
    }

    /// The cursor stays where the user puts it, whatever a load in flight meant to do with it.
    pub(super) fn leave_pages_loading(&mut self) {
        for load in self.loading_pages.values_mut() {
            load.then = Then::Stay;
        }
    }
}
