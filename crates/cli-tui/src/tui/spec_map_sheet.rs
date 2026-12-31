// implements: task-specs-screen
//! What the map of the specs opens as a sheet: the node selected on it, and what can be added to a
//! spec.
use alondra_view_model::action_id::{ActionId, Verb};
use alondra_view_model::{Action, ActionOption, Input, Link, LocalLink, MapKind, MapNode, SheetChange, Style};

use super::spec_sheet::{Start, Wanted, What};
use super::App;

pub(super) fn start_of(option: &str) -> Option<Start> {
    Start::ALL.get(option.strip_prefix("start-")?.parse::<usize>().ok()?).copied()
}

impl App {
    /// The node of the map on screen the commands are on.
    fn map_node(&self) -> Option<&MapNode> {
        let shell = self.shell.as_ref()?;
        let view = self.card_view.as_ref().filter(|view| view.key == shell.key)?;
        shell.map(view).and_then(|map| shell.map.node(map))
    }

    /// What the sheet of the selected node is; none where the link is not followed from the map.
    pub(super) fn sheet_wanted(&self, path: &str, line: u32) -> Option<Wanted> {
        let node = self.map_node()?;
        let mut locked = false;
        let what = match node.kind {
            MapKind::Spec | MapKind::Scenario => What::Element,
            MapKind::Decision => {
                locked = !node.mark.as_ref().is_some_and(|mark| mark.change == SheetChange::New);
                What::Decision
            }
            MapKind::Machine => What::Machine,
            MapKind::Component => What::Component,
            MapKind::File if path.ends_with("probata.toml") => What::Settings,
            MapKind::File => What::Any,
            _ => return None,
        };
        Some(Wanted { what, line, locked, start: None })
    }

    /// Where the file of the selected spec is.
    fn spec_place(&self) -> Option<(String, String, u32)> {
        let shell = self.shell.as_ref()?;
        let view = self.card_view.as_ref().filter(|view| view.key == shell.key)?;
        let map = shell.map(view)?;
        let node = shell.map.node(map).filter(|node| node.kind == MapKind::Spec)?;
        let actions = node.actions.iter().cloned().chain(map.actions.iter().filter_map(|action| super::spec_map::on_node(action, map, node)));
        actions.into_iter().find_map(|action| match action.link {
            Some(Link::Local { local: LocalLink::SpecEditor { task, path, line } }) => Some((task, path, line)),
            _ => None,
        })
    }

    /// Adding to a spec offers what to describe, in place of asking for a title.
    pub(super) fn with_starts(&self, mut action: Action) -> Action {
        let adds = ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::SpecText && id.extra.as_deref().is_some_and(|extra| extra.starts_with("add-")));
        if !adds || self.spec_place().is_none() || !action.options.iter().any(|option| option.id == "scenario") {
            return action;
        }
        action.options = Start::ALL.iter().enumerate().map(|(n, start)| ActionOption {
            id: format!("start-{n}"), label: start.label().to_owned(), description: None, style: Style::Plain, input: Input::None, key: None, link: None, then: None,
        }).collect();
        action
    }

    pub(super) fn start_sheet(&mut self, _action: &Action, start: Start) {
        let Some((task, path, line)) = self.spec_place() else { return };
        self.open_spec_sheet(&task, &path, Wanted { what: What::Element, line, locked: false, start: Some(start) });
    }
}
