// implements: task-specs-screen
//! The sheet of a state machine, a `[machine.<name>]` table of a component's settings: its states
//! and what can happen. Only the lines of what changed are written again.
use toml::de::{DeTable, DeValue};
use toml::Spanned;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub name: String,
    pub initial: bool,
    pub is_final: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub from: Vec<String>,
    pub to: String,
    pub guard: String,
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub id: String,
    pub states: Vec<State>,
    pub events: Vec<Event>,
    text: String,
    states_at: Option<std::ops::Range<usize>>,
    events_at: Option<std::ops::Range<usize>>,
    /// Each event as it was read, with its span.
    read_events: Vec<(Event, std::ops::Range<usize>)>,
    read_states: Vec<State>,
    /// Where a key that is missing goes: the end of the table's header line.
    header_end: usize,
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn string<'a>(table: &'a DeTable<'_>, key: &str) -> &'a str {
    table.get(key).and_then(|value| value.get_ref().as_str()).unwrap_or_default()
}

fn event_of(value: &Spanned<DeValue<'_>>) -> Option<Event> {
    let table = value.get_ref().as_table()?;
    let from = match table.get("from").map(Spanned::get_ref) {
        Some(DeValue::String(from)) => vec![from.to_string()],
        Some(value) => value.as_array().into_iter().flat_map(|items| items.iter()).filter_map(|item| item.get_ref().as_str().map(str::to_owned)).collect(),
        None => vec![],
    };
    Some(Event { name: string(table, "event").to_owned(), from, to: string(table, "to").to_owned(), guard: string(table, "guard").to_owned() })
}

fn render_event(event: &Event) -> String {
    let from = match event.from.as_slice() {
        [one] => quoted(one),
        many => format!("[{}]", many.iter().map(|state| quoted(state)).collect::<Vec<_>>().join(", ")),
    };
    let mut out = format!("{{ event = {}, from = {from}, to = {}", quoted(&event.name), quoted(&event.to));
    if !event.guard.is_empty() {
        out.push_str(&format!(", guard = {}", quoted(&event.guard)));
    }
    out.push_str(" }");
    out
}

fn render_state(state: &State) -> String {
    let mut name = state.name.clone();
    if state.initial {
        name.push('*');
    }
    if state.is_final {
        name.push('!');
    }
    quoted(&name)
}

/// The line, counted from 1, of the header `[machine.<id>]`.
pub fn line_of(text: &str, id: &str) -> Option<u32> {
    let header = format!("[machine.{id}]");
    text.lines().position(|line| line.trim() == header).map(|at| at as u32 + 1)
}

/// The machine whose header is on `line`.
pub fn id_at(text: &str, line: u32) -> Option<String> {
    let line = text.lines().nth((line as usize).checked_sub(1)?)?.trim();
    line.strip_prefix("[machine.")?.strip_suffix(']').map(str::to_owned)
}

impl Machine {
    pub fn open(text: &str, id: &str) -> Option<Machine> {
        let (table, _) = DeTable::parse_recoverable(text);
        let machine = table.get_ref().get("machine")?.get_ref().as_table()?.get(id)?.get_ref().as_table()?;
        let header = format!("[machine.{id}]");
        let at = text.find(&header)?;
        let header_end = at + text[at..].find('\n').map_or(text.len() - at, |end| end + 1);
        let states_value = machine.get("states");
        let states: Vec<State> = states_value.and_then(|value| value.get_ref().as_array()).into_iter().flat_map(|items| items.iter())
            .filter_map(|item| item.get_ref().as_str())
            .map(|name| State { name: name.trim_end_matches(['*', '!']).to_owned(), initial: name.contains('*'), is_final: name.contains('!') })
            .collect();
        let events_value = machine.get("transitions");
        let read_events: Vec<(Event, std::ops::Range<usize>)> = events_value.and_then(|value| value.get_ref().as_array()).into_iter().flat_map(|items| items.iter())
            .filter_map(|item| Some((event_of(item)?, item.span()))).collect();
        Some(Machine {
            id: id.to_owned(), states: states.clone(), events: read_events.iter().map(|(event, _)| event.clone()).collect(),
            text: text.to_owned(), states_at: states_value.map(Spanned::span), events_at: events_value.map(Spanned::span),
            read_events, read_states: states, header_end,
        })
    }

    /// The drawing of the states, as the map of the specs draws it.
    pub fn diagram(&self) -> String {
        let escaped = |text: &str| -> String {
            text.chars().map(|sign| match sign {
                '"' | '#' | ';' | ':' | '|' | '%' | '<' | '>' | '[' | ']' | '{' | '}' | '\\' | '&' | '`' => format!("#{};", u32::from(sign)),
                '\n' | '\r' | '\t' => " ".into(),
                other => other.into(),
            }).collect()
        };
        let mut names: Vec<&str> = self.states.iter().map(|state| state.name.as_str()).collect();
        let mut arrows = vec![];
        for event in &self.events {
            let says = match event.guard.as_str() {
                "" => event.name.clone(),
                guard => format!("{} [{guard}]", event.name),
            };
            for from in &event.from {
                let mut at = |name| names.iter().position(|state| *state == name).unwrap_or_else(|| {
                    names.push(name);
                    names.len() - 1
                });
                let (from, to) = (at(from.as_str()), at(event.to.as_str()));
                arrows.push(format!("  n{from} --> n{to} : {}", escaped(&says)));
            }
        }
        let mut lines = vec!["stateDiagram-v2".to_owned()];
        lines.extend(names.iter().enumerate().map(|(n, name)| format!("  state \"{}\" as n{n}", escaped(name))));
        lines.extend(self.states.iter().enumerate().filter(|(_, state)| state.initial).map(|(n, _)| format!("  [*] --> n{n}")));
        lines.extend(arrows);
        lines.extend(self.states.iter().enumerate().filter(|(_, state)| state.is_final).map(|(n, _)| format!("  n{n} --> [*]")));
        lines.join("\n")
    }

    pub fn state(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|state| state.name == name)
    }

    /// Takes out a state and every event that leads to it or starts only from it.
    pub fn remove_state(&mut self, at: usize) {
        let name = self.states.remove(at).name;
        self.events.retain_mut(|event| {
            let only = event.from.len() == 1 && event.from[0] == name;
            event.from.retain(|from| *from != name);
            event.to != name && !only
        });
    }

    /// Whether anything names the state at `at`.
    pub fn used(&self, at: usize) -> bool {
        let name = &self.states[at].name;
        self.events.iter().any(|event| event.to == *name || event.from.contains(name))
    }

    pub fn rename_state(&mut self, at: usize, name: &str) {
        let old = std::mem::replace(&mut self.states[at].name, name.to_owned());
        for event in &mut self.events {
            event.from.iter_mut().filter(|from| **from == old).for_each(|from| *from = name.to_owned());
            if event.to == old {
                event.to = name.to_owned();
            }
        }
    }

    fn states_text(&self) -> String {
        format!("[{}]", self.states.iter().map(render_state).collect::<Vec<_>>().join(", "))
    }

    /// The array of the events: the ones that stay keep their bytes, and what is between them.
    fn events_text(&self) -> String {
        let Some(at) = self.events_at.clone() else {
            return format!("[{}]", self.events.iter().map(|event| format!("\n  {},", render_event(event))).collect::<String>() + "\n");
        };
        let old = &self.text[at.clone()];
        let relative: Vec<(usize, usize)> = self.read_events.iter().map(|(_, span)| (span.start - at.start, span.end - at.start)).collect();
        let mut out = String::new();
        if let Some((first, _)) = relative.first() {
            out.push_str(&old[..*first]);
        } else {
            out.push_str("[\n  ");
        }
        let kept: Vec<Option<usize>> = self.events.iter().enumerate().map(|(n, event)| {
            self.read_events.iter().position(|(read, _)| read == event).or_else(|| {
                (self.events.len() == self.read_events.len()).then_some(n)
            })
        }).collect();
        let separator = relative.first().and_then(|_| relative.get(1)).map_or_else(
            || if old.contains('\n') { ",\n  ".to_owned() } else { ", ".to_owned() },
            |second| old[relative[0].1..second.0].to_owned());
        for (n, event) in self.events.iter().enumerate() {
            if n > 0 {
                match kept[n].filter(|k| *k > 0 && kept[n - 1] == Some(k - 1)) {
                    Some(k) => out.push_str(&old[relative[k - 1].1..relative[k].0]),
                    None => out.push_str(&separator),
                }
            }
            match kept[n].filter(|k| self.read_events[*k].0 == *event) {
                Some(k) => out.push_str(&old[relative[k].0..relative[k].1]),
                None => out.push_str(&render_event(event)),
            }
        }
        match relative.last() {
            Some((_, end)) => out.push_str(&old[*end..]),
            None => out.push_str(if old.contains('\n') { ",\n]" } else { "\n]" }),
        }
        out
    }

    pub fn render(&self) -> String {
        let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![];
        if self.states != self.read_states {
            match &self.states_at {
                Some(at) => edits.push((at.clone(), self.states_text())),
                None => edits.push((self.header_end..self.header_end, format!("states = {}\n", self.states_text()))),
            }
        }
        if self.events.len() != self.read_events.len() || self.events.iter().zip(&self.read_events).any(|(event, (read, _))| event != read) {
            match &self.events_at {
                Some(at) => edits.push((at.clone(), self.events_text())),
                None => {
                    let after = self.states_at.as_ref().map_or(self.header_end, |at| at.end + self.text[at.end..].find('\n').map_or(self.text.len() - at.end, |end| end + 1));
                    edits.push((after..after, format!("transitions = {}\n", self.events_text())));
                }
            }
        }
        edits.sort_by_key(|(range, _)| range.start);
        let mut out = self.text.clone();
        for (range, new) in edits.into_iter().rev() {
            out.replace_range(range, &new);
        }
        out
    }
}
