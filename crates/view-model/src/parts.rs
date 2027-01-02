// implements: view-protocol/large-cards
//! A screen of a card divided when it does not fit one answer: the first part keeps its message,
//! its buttons and all that fits, and every further part is a screen the section «Documents» opens.
//! Nothing is left out: a text breaks between its blocks, a list between its rows, a spec between
//! its scenarios and a map between its elements.
use crate::text::{t, tf, Lang};
use crate::{Action, Card, Fact, Facts, Item, Link, MapBlock, MapKind, Section, Tone, View};
use alondra_domain_model::clip;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, VecDeque};

mod cut;
#[cfg(test)]
mod tests;

const DOCUMENTS: &str = "documents";
/// The sections a card draws after its documents.
const AFTER_DOCUMENTS: [&str; 3] = ["technical", "context", "history"];
/// The most bytes of one link to a part, of the line that says a text goes on and of the notice of
/// an element whose detail moved, each without the key it opens.
const LINK: usize = 224;
/// The most of them a section takes: the line under it, and on its map the notice of the element
/// that was divided and the one of the elements that are elsewhere.
const POINTERS: usize = 3;
/// The room left in a part for what holds a piece: its section, its item and their marks.
const HOLDER: usize = 4096;
/// The longest name of a screen or a piece a part repeats.
const NAME: usize = 160;
/// The most bytes an answer explains itself with on its button; the rest is read as text.
const EXPLANATION: usize = 8 * 1024;

/// The key of a further part: `delivery_spec:<key of the screen>:part-<number>`. The apps refuse a
/// key they do not know, installed ones included, and of the longer keys they take only this kind
/// opens a plain screen that draws every item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartKey {
    pub whole: String,
    pub number: usize,
}

const PREFIX: &str = "delivery_spec:";

impl PartKey {
    pub fn parse(key: &str) -> Option<Self> {
        let (whole, digits) = key.strip_prefix(PREFIX)?.rsplit_once(":part-")?;
        let number = digits.parse().ok().filter(|number: &usize| *number >= 2 && number.to_string() == digits)?;
        divisible(whole).then(|| Self { whole: whole.to_owned(), number })
    }

    /// The key itself, or none for a screen that is never divided.
    pub fn key(&self) -> Option<String> {
        divisible(&self.whole).then(|| format!("{PREFIX}{}:part-{}", self.whole, self.number))
    }
}

/// Whether `key` opens a card or a screen a card opens: the ones that are divided.
pub fn divisible(key: &str) -> bool {
    match key.split_once(':') {
        Some(("card", id)) => !id.contains(':'),
        Some(("document", id)) => is_document(id),
        Some(("delivery_spec", tail)) => tail.split(':').count() == 2,
        Some(("task_specs", tail)) => matches!(tail.split(':').collect::<Vec<_>>()[..], [_] | [_, "card", _]),
        _ => false,
    }
}

/// Whether a document lives inside its card, so its text travels in its screen.
fn is_document(id: &str) -> bool {
    id.rsplit_once('.').is_some_and(|(_, part)| part == "report" || part.starts_with("file-"))
}

/// The parts `view` is sent in, each of at most `budget` bytes: itself alone when it fits.
pub fn divide(view: View, budget: usize, lang: Lang) -> Vec<View> {
    if weight(&view) <= budget || !divisible(&view.key) {
        return vec![view];
    }
    Division::new(view, budget, lang).parts()
}

fn part_key(whole: &str, number: usize) -> Option<String> {
    PartKey { whole: whole.to_owned(), number }.key()
}

/// The bytes `value` takes in an answer.
pub fn weight<T: Serialize + ?Sized>(value: &T) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).expect("view serialization");
    count.0
}

/// What a part takes from the section at `section`.
struct Piece {
    section: usize,
    item: Item,
}

struct Division {
    first: View,
    lang: Lang,
    key: String,
    title: String,
    /// The sections as further parts title them.
    headers: Vec<Section>,
    /// What one answer has for the pieces of the first part, and of any further one.
    room: usize,
    further_room: usize,
}

impl Division {
    fn new(mut view: View, budget: usize, lang: Lang) -> Self {
        let whole = weight(&view);
        let key = view.key.clone();
        let title = clip(view.title.as_deref().unwrap_or_default(), NAME);
        if weight(&view.title) > HOLDER { view.title = Some(title.clone()); }
        unburden_buttons(&mut view);
        let headers: Vec<Section> = view.sections.iter().map(header).collect();
        let links = (2 * whole / budget + 3) * (LINK + key.len()) + LINK + 6 * NAME;
        let pointers = POINTERS * view.sections.len() * (LINK + key.len());
        let mut shell = view.clone();
        for section in &mut shell.sections {
            section.items.retain(|item| !divides(item));
        }
        let further = further_view(&view, &key, &title, vec![]);
        Self {
            room: budget.saturating_sub(weight(&shell) + links + pointers),
            further_room: budget.saturating_sub(weight(&further) + links),
            first: view, lang, key, title, headers,
        }
    }

    fn parts(mut self) -> Vec<View> {
        let mut rest = self.fill_first();
        let mut further: Vec<Vec<Piece>> = vec![];
        while !rest.is_empty() {
            let part = self.fill_further(&mut rest);
            further.push(part);
        }
        self.finish(further)
    }

    /// Leaves in the first part what fits and returns the rest, in reading order. What is short
    /// stays, whatever comes before it, unless there is so much of it that it is what does not fit.
    fn fill_first(&mut self) -> VecDeque<Piece> {
        let most = self.further_room.saturating_sub(2 * HOLDER);
        for section in &mut self.first.sections {
            section.items = std::mem::take(&mut section.items).into_iter().flat_map(|item| cut::nameable(item, most, self.lang)).collect();
        }
        let short = |bytes: usize| bytes <= self.room / 8;
        let all_short: usize = self.first.sections.iter().flat_map(|section| &section.items).filter(|item| divides(item)).map(|item| weight(item) + 1).filter(|bytes| short(*bytes)).sum();
        let keep_short = all_short <= self.room / 2;
        let mut left = self.room - if keep_short { all_short } else { 0 };
        let mut full = false;
        let mut rest = VecDeque::new();
        for (at, section) in self.first.sections.iter_mut().enumerate() {
            for item in std::mem::take(&mut section.items) {
                let bytes = weight(&item) + 1;
                if !divides(&item) || keep_short && short(bytes) {
                    section.items.push(item);
                } else if !full && bytes <= left {
                    left -= bytes;
                    section.items.push(item);
                } else if full {
                    rest.push_back(Piece { section: at, item });
                } else {
                    full = true;
                    match cut::first(item, left.saturating_sub(1), LINK + self.key.len()) {
                        Ok((head, tail)) => {
                            section.items.push(head);
                            rest.push_back(Piece { section: at, item: tail });
                        }
                        Err(item) => rest.push_back(Piece { section: at, item: *item }),
                    }
                }
            }
        }
        rest
    }

    fn fill_further(&self, rest: &mut VecDeque<Piece>) -> Vec<Piece> {
        let mut part: Vec<Piece> = vec![];
        let mut left = self.further_room;
        while let Some(piece) = rest.pop_front() {
            let holder = if part.last().is_some_and(|last| last.section == piece.section) { 0 } else { weight(&self.headers[piece.section]) + LINK + self.key.len() + 1 };
            let bytes = weight(&piece.item) + 1;
            if holder + bytes <= left {
                left -= holder + bytes;
                part.push(piece);
                continue;
            }
            let Piece { section, item } = piece;
            match cut::next(item, left.saturating_sub(holder + POINTERS * (LINK + self.key.len() + 1)), part.is_empty()) {
                Ok((_, tail)) if part.is_empty() && weight(&tail) + 1 >= bytes => {
                    let name = self.headers[section].title.clone().unwrap_or_else(|| self.title.clone());
                    part.push(Piece { section, item: cut::named(&name, bytes, self.lang) });
                }
                Ok((head, tail)) => {
                    part.push(Piece { section, item: head });
                    rest.push_front(Piece { section, item: tail });
                }
                Err(item) if part.is_empty() => {
                    let name = self.headers[section].title.clone().unwrap_or_else(|| self.title.clone());
                    part.push(Piece { section, item: cut::named(&name, weight(&item), self.lang) });
                }
                Err(item) => rest.push_front(Piece { section, item: *item }),
            }
            break;
        }
        part
    }

    fn finish(self, further: Vec<Vec<Piece>>) -> Vec<View> {
        let Self { mut first, lang, key, title, headers, .. } = self;
        let total = further.len() + 1;
        let mut parts: Vec<Vec<(usize, Vec<Item>)>> = vec![first.sections.iter_mut().map(|section| std::mem::take(&mut section.items)).enumerate().collect()];
        parts.extend(further.into_iter().map(|pieces| pieces.into_iter().fold(vec![], |mut grouped: Vec<(usize, Vec<Item>)>, piece| {
            match grouped.last_mut().filter(|(section, _)| *section == piece.section) {
                Some((_, items)) => items.push(piece.item),
                None => grouped.push((piece.section, vec![piece.item])),
            }
            grouped
        })));
        for part in 0..total {
            let (before, after) = parts.split_at_mut(part + 1);
            for (section, items) in &mut before[part] {
                let later: Vec<(usize, &[Item])> = after.iter().enumerate()
                    .filter_map(|(n, sections)| sections.iter().find(|(at, _)| at == section).map(|(_, items)| (part + n + 2, items.as_slice())))
                    .collect();
                point_on(items, &later, &key, total, lang);
            }
        }
        let links = |own: usize| (2..=total).filter(|number| *number != own).map(|number| Fact {
            kind: None, label: t!(lang, "Continued", "Continuación").into(), value: name(number, total, lang), tone: None,
            link: part_key(&key, number).map(|key| Link::View { key }),
        }).collect::<Vec<_>>();
        let mut views = Vec::with_capacity(total);
        for (at, sections) in parts.into_iter().enumerate() {
            let number = at + 1;
            let mut view = if number == 1 {
                for (section, items) in sections { first.sections[section].items = items; }
                first.clone()
            } else {
                let sections = sections.into_iter().map(|(section, items)| Section { items, ..headers[section].clone() }).collect();
                let titled = if title.is_empty() { name(number, total, lang) } else { format!("{} · {title}", name(number, total, lang)) };
                further_view(&first, &part_key(&key, number).unwrap_or_default(), &titled, sections)
            };
            let mut documents = links(number);
            if number > 1 {
                let label = if key.starts_with("card:") { t!(lang, "Card", "Tarjeta") } else { t!(lang, "First part", "Primera parte") };
                let value = if title.is_empty() { name(1, total, lang) } else { title.clone() };
                documents.insert(0, Fact { kind: None, label: label.into(), value, tone: None, link: Some(Link::View { key: key.clone() }) });
            }
            if total > 1 { link_documents(&mut view, documents, lang); }
            view.version = crate::screens::version(&view);
            views.push(view);
        }
        views
    }
}

/// Whether an item gives way when a screen does not fit. The card with its buttons, a form, a
/// notice and what acts never do.
fn divides(item: &Item) -> bool {
    matches!(item, Item::Markdown(_) | Item::Facts(_) | Item::Row(_) | Item::Checks(_) | Item::Timeline(_) | Item::SpecSheet(_) | Item::SpecMap(_) | Item::DecisionSheet(_))
}

fn header(section: &Section) -> Section {
    Section {
        id: section.id.clone(), title: section.title.clone(), count: None, collapsed: false, items: vec![], card_ids: vec![], card_waits: vec![],
        more: None, style: section.style, actions: vec![], tab: None, only: None,
    }
}

fn further_view(first: &View, key: &str, title: &str, sections: Vec<Section>) -> View {
    View {
        account_configuration: None, protocol: first.protocol, data_epoch: first.data_epoch.clone(),
        view: if first.view == "card" { "document".into() } else { first.view.clone() },
        key: key.into(), client: first.client, version: first.version.clone(), cursor: first.cursor.clone(), title: Some(title.into()), summary: None,
        status: first.status.clone(), sections, tabs: vec![], empty: None, notices: vec![], service: first.service.clone(), first_cards: vec![],
    }
}

fn name(number: usize, total: usize, lang: Lang) -> String {
    tf!(lang, "Part {number} of {total}", "Parte {number} de {total}")
}

/// Says where a section goes on: under it, or on each element of its map whose detail moved.
fn point_on(items: &mut Vec<Item>, later: &[(usize, &[Item])], key: &str, total: usize, lang: Lang) {
    let Some((next, _)) = later.first() else { return };
    let mut shown = BTreeSet::new();
    let elsewhere = |shown: &BTreeSet<String>| later.iter().find(|(_, items)| held(items).any(|id| !shown.contains(id))).map(|(number, _)| *number);
    let mut goes_on: HashMap<&str, usize> = HashMap::new();
    for (number, items) in later {
        for id in held(items) { goes_on.entry(id).or_insert(*number); }
    }
    let notice = |number: usize, text: String| MapBlock::Notice { text, tone: Tone::Info, link: part_key(key, number).map(|key| Link::View { key }) };
    for map in items.iter_mut().filter_map(|item| match item { Item::SpecMap(map) => Some(map), _ => None }) {
        shown.extend(map.nodes.iter().map(|node| node.id.clone()));
        for node in &mut map.nodes {
            if let Some(&number) = goes_on.get(node.id.as_str()) {
                let part = name(number, total, lang);
                node.blocks.push(notice(number, tf!(lang, "The detail of this element is in “{part}”.", "El detalle de este elemento está en «{part}».")));
            }
        }
        if let Some(summary) = map.nodes.iter_mut().find(|node| node.kind == MapKind::Summary) && let Some(number) = elsewhere(&shown) {
            let part = name(number, total, lang);
            summary.blocks.push(notice(number, tf!(lang, "More elements are in “{part}”.", "Hay más elementos en «{part}».")));
        }
    }
    let only_details = later.iter().flat_map(|(_, items)| items.iter()).all(|item| matches!(item, Item::SpecMap(_))) && elsewhere(&shown).is_none();
    if !only_details {
        let part = name(*next, total, lang);
        items.push(cut::plain(tf!(lang, "This is long and goes on in “{part}”, under Documents.", "Es largo y sigue en «{part}», en Documentos.")));
    }
}

/// The elements the maps of a part hold, without the ones that only lead to them.
fn held(items: &[Item]) -> impl Iterator<Item = &str> {
    items.iter().filter_map(|item| match item { Item::SpecMap(map) => Some(map), _ => None }).flat_map(|map| cut::held(map)).map(|node| node.id.as_str())
}

fn link_documents(view: &mut View, links: Vec<Fact>, lang: Lang) {
    if let Some(section) = view.sections.iter_mut().find(|section| section.id == DOCUMENTS) {
        match section.items.iter_mut().find_map(|item| match item { Item::Facts(facts) => Some(facts), _ => None }) {
            Some(facts) => facts.items.extend(links),
            None => section.items.push(Item::Facts(Facts { items: links })),
        }
        return;
    }
    let at = view.sections.iter().position(|section| AFTER_DOCUMENTS.contains(&section.id.as_str()) && view.view == "card").unwrap_or(view.sections.len());
    view.sections.insert(at, Section {
        id: DOCUMENTS.into(), title: Some(t!(lang, "Documents", "Documentos").into()), count: None, collapsed: false, items: vec![Item::Facts(Facts { items: links })],
        card_ids: vec![], card_waits: vec![], more: None, style: None, actions: vec![], tab: None, only: None,
    });
}

/// Takes from the buttons of a card the explanations too long for one, and leaves them as text the
/// parts can divide, unless the card already says them.
fn unburden_buttons(view: &mut View) {
    let mut long: Vec<(String, String)> = vec![];
    let mut take = |label: &str, description: &mut Option<String>| {
        if description.as_ref().is_some_and(|text| text.len() > EXPLANATION) && let Some(text) = description.take() {
            *description = Some(clip(&text, NAME));
            long.push((label.to_owned(), text));
        }
    };
    let mut lighten = |action: &mut Action| {
        take(&action.label, &mut action.description);
        for option in &mut action.options { take(&option.label, &mut option.description); }
    };
    for item in view.sections.iter_mut().flat_map(|section| &mut section.items) {
        if let Item::Card(Card { actions, more, reply, .. }) = item {
            for action in actions.iter_mut().chain(more).chain(reply) { lighten(action.on_client()); }
        }
    }
    let said = |text: &str| view.sections.iter().flat_map(|section| &section.items).any(|item| matches!(item, Item::Markdown(markdown) if markdown.text.contains(text)));
    let unsaid: Vec<Item> = long.into_iter().filter(|(_, text)| !said(text)).map(|(label, text)| cut::plain(format!("**{label}**\n\n{text}"))).collect();
    if unsaid.is_empty() { return; }
    match view.sections.iter_mut().find(|section| section.id == "content") {
        Some(content) => content.items.extend(unsaid),
        None => {
            let at = view.sections.iter().position(|section| section.id == "card").map_or(0, |at| at + 1);
            view.sections.insert(at, Section {
                id: "content".into(), title: None, count: None, collapsed: false, items: unsaid, card_ids: vec![], card_waits: vec![],
                more: None, style: None, actions: vec![], tab: None, only: None,
            });
        }
    }
}
