//! The changes a user asks of the agent on the nodes of a waiting map: the action that asks for
//! one on every node, each waiting change shown on its node, the summary that lists them and the
//! action that sends them all together. The domain keeps the changes; this only shows them.
use super::{
    action_id::{ActionId, Verb},
    common,
    text::{t, tf},
    Action, ActionBar, Client, Confirm, Input, Item, Lang, MapBlock, MapKind, MapLine, MapNode, Notice, Style, Tone,
};
use alondra_domain_model::{RequestedChange, Task};

/// The waiting map of `task`, which holds the changes asked for on it.
pub(super) struct Requests<'a> {
    pub task: &'a Task,
    pub client: Client,
}

fn count_words(n: usize, client: Client, lang: Lang) -> String {
    let waiting = match (n, lang) {
        (1, Lang::Es) => "1 cambio pedido sin enviar".to_owned(),
        (n, Lang::Es) => format!("{n} cambios pedidos sin enviar"),
        (1, _) => "1 requested change not sent".to_owned(),
        (n, _) => format!("{n} requested changes not sent"),
    };
    if client == Client::Ios {
        return waiting;
    }
    let sends = if n == 1 { t!(lang, "s sends it", "s lo envía") } else { t!(lang, "s sends them", "s los envía") };
    format!("{waiting} · {sends}")
}

impl Requests<'_> {
    fn action(&self, extra: &str, label: &str, key: &str, style: Style) -> Option<Action> {
        let mut action = common::action(Verb::RequestedChange, &self.task.id.0, self.task.revision, label, style)?;
        action.id = ActionId::new(Verb::RequestedChange, &self.task.id.0, self.task.revision, Some(extra.to_owned())).ok()?.to_string();
        action.key = Some(key.into());
        Some(action)
    }

    fn ask(&self, lang: Lang) -> Option<Action> {
        let mut action = self.action("ask", t!(lang, "Request a change", "Pedir un cambio"), "c", Style::Secondary)?;
        action.input = Input::Text { placeholder: t!(lang, "What should change?", "¿Qué debería cambiar?").into(), required: true, multiline: true, secret: false };
        Some(action)
    }

    fn send(&self, n: usize, lang: Lang) -> Option<Action> {
        let mut action = self.action("send", t!(lang, "Send the requested changes", "Enviar los cambios pedidos"), "s", Style::Primary)?;
        action.confirm = Some(Confirm {
            title: if n == 1 {
                t!(lang, "Send the requested change to the agent?", "¿Enviar el cambio pedido al agente?").into()
            } else {
                tf!(lang, "Send the {n} requested changes to the agent?", "¿Enviar los {n} cambios pedidos al agente?")
            },
            message: t!(lang, "The agent receives them together, as your request for changes.", "El agente los recibe juntos, como tu petición de cambios.").into(),
            button: t!(lang, "Send", "Enviar").into(),
            cancel: None,
        });
        Some(action)
    }

    fn block(&self, change: &RequestedChange, label: String, about: Option<String>, with_keys: bool, lang: Lang) -> MapBlock {
        let mut edit = self.action(&format!("edit-{}", change.id), t!(lang, "Edit the request", "Editar la petición"), "E", Style::Secondary);
        if let Some(edit) = &mut edit {
            edit.input = Input::Text { placeholder: t!(lang, "What should change?", "¿Qué debería cambiar?").into(), required: true, multiline: true, secret: false };
        }
        let mut remove = self.action(&format!("rm-{}", change.id), t!(lang, "Remove the request", "Quitar la petición"), "X", Style::Destructive);
        if !with_keys {
            edit.iter_mut().chain(remove.iter_mut()).for_each(|action| action.key = None);
        }
        MapBlock::Requested { label, text: change.text.clone(), about, orphaned: change.orphaned, actions: edit.into_iter().chain(remove).collect() }
    }

    /// What a card that draws no map says and offers of the changes asked for.
    pub(super) fn card_items(&self, lang: Lang) -> Vec<Item> {
        let n = self.task.specs.requested.iter().count();
        let actions = self.ask(lang).into_iter().chain((n > 0).then(|| self.send(n, lang)).flatten()).collect();
        let mut items = vec![Item::Actions(ActionBar { actions })];
        if n > 0 {
            items.push(Item::Notice(Notice { text: count_words(n, self.client, lang), tone: Tone::Info, action: None }));
        }
        items
    }

    /// Puts the action that asks for a change on every node but those `without_their_own`, which
    /// the map's asks for; each waiting change on its node, and the list of them all, with the
    /// action that sends them, on the summary.
    pub(super) fn decorate(&self, summary: &mut String, nodes: &mut [MapNode], map_actions: &mut Vec<Action>, without_their_own: &std::collections::BTreeSet<String>, lang: Lang) {
        let waiting = &self.task.specs.requested;
        for node in nodes.iter_mut().filter(|node| !without_their_own.contains(&node.id)) {
            node.actions.extend(self.ask(lang));
        }
        map_actions.extend(self.ask(lang));
        if waiting.is_empty() {
            return;
        }
        let present: std::collections::BTreeSet<String> = nodes.iter().map(|node| node.id.clone()).collect();
        let mut homeless = vec![];
        for change in waiting.iter() {
            let home = (!change.orphaned && present.contains(&change.element)).then(|| change.element.clone());
            match home.and_then(|id| nodes.iter_mut().find(|node| node.id == id)) {
                Some(node) => {
                    let first = !node.blocks.iter().any(|block| matches!(block, MapBlock::Requested { .. }));
                    node.blocks.push(self.block(change, t!(lang, "Your request", "Tu petición").into(), None, first, lang));
                }
                None => homeless.push(change),
            }
        }
        let n = waiting.len();
        *summary = format!("{summary} · {}", count_words(n, self.client, lang));
        map_actions.extend(self.send(n, lang));
        let Some(first) = nodes.iter_mut().find(|node| node.kind == MapKind::Summary) else { return };
        let listed = |passage: bool| -> Vec<MapLine> {
            waiting.iter().filter(|change| change.element.starts_with("passage:") == passage).map(|change| {
                let gone = if change.orphaned { format!("{} · ", t!(lang, "its element is gone", "su elemento ya no está")) } else { String::new() };
                let node = (!change.orphaned && present.contains(&change.element)).then(|| change.element.clone());
                MapLine { text: change.title.clone(), detail: Some(format!("{gone}{}", change.text)), mark: None, state: None, node }
            }).collect()
        };
        let on_elements = listed(false);
        if !on_elements.is_empty() {
            first.blocks.push(MapBlock::Lines { label: Some(t!(lang, "Requested changes", "Cambios pedidos").into()), lines: on_elements });
        }
        let in_the_plan = listed(true);
        if !in_the_plan.is_empty() {
            first.blocks.push(MapBlock::Lines { label: Some(t!(lang, "In the plan", "En el plan").into()), lines: in_the_plan });
        }
        let mut keyed = !first.blocks.iter().any(|block| matches!(block, MapBlock::Requested { .. }));
        for change in homeless {
            let label = format!("{} · {}", t!(lang, "Your request", "Tu petición"), change.title);
            first.blocks.push(self.block(change, label, Some(change.title.clone()), std::mem::take(&mut keyed), lang));
        }
    }
}
