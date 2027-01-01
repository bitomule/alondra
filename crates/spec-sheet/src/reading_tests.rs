//! The sheets of every spec of this repository, read beside what Probata reads of them.
use crate::decision::Decision;
use crate::feature::{self, Element, Kind, Phase, JUDGMENTS};
use crate::machine::{self, Machine};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    match std::env::var("RUNFILES_DIR").or_else(|_| std::env::var("TEST_SRCDIR")) {
        Ok(runfiles) => Path::new(&runfiles).join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into())),
        Err(_) => Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    }
}

fn read(folder: &Path, root: &Path, sources: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())) {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            read(&path, root, sources);
        } else if path.extension().is_some_and(|extension| ["feature", "md", "toml"].iter().any(|wanted| extension == *wanted)) {
            let name = path.strip_prefix(root).expect("under the root").to_str().expect("a UTF-8 path").to_owned();
            sources.push((name, std::fs::read_to_string(&path).expect("a readable spec")));
        }
    }
}

// spec: task-specs-screen/spec-sheet/the-sheet-reads-what-probata-reads
#[test]
fn every_sheet_holds_what_probata_reads_and_writes_the_file_back_as_it_was() {
    let root = root();
    let mut sources = vec![];
    read(&root.join("specs"), &root, &mut sources);
    sources.sort();
    let (model, _) = probata::analyze(&sources);
    let (mut scenarios, mut decisions) = (0, 0);
    for (path, text) in &sources {
        if path.ends_with(".feature") {
            for (line, kind, title) in feature::outline(text) {
                let at = format!("{path}:{line}");
                let element = Element::open(text, line).unwrap_or_else(|| panic!("{at} has no sheet"));
                assert_eq!(&element.render(), text, "{at}");
                assert_eq!(element.title, title, "{at}");
                let found = model.components.values()
                    .flat_map(|component| component.rules.iter())
                    .find(|rule| &rule.loc.file == path && rule.loc.line == line);
                let Some(rule) = found else {
                    assert_eq!(kind, Kind::Spec, "{at}: Probata reads no rule here");
                    continue;
                };
                assert_eq!(rule.title, element.title, "{at}");
                let props = probata::rules::props_json(&rule.props);
                let texts = |key: &str| -> Vec<String> {
                    let value = &props[key];
                    value.as_str().map(str::to_owned).into_iter()
                        .chain(value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)))
                        .collect()
                };
                // A spec above gives its tags to the scenarios under it.
                let above: Vec<Element> = if kind == Kind::Spec {
                    vec![]
                } else {
                    feature::above(text, line).into_iter().filter_map(|(at, _)| Element::open(text, at)).collect()
                };
                let lines: Vec<&Element> = above.iter().chain([&element]).collect();
                let table = |table: &feature::Table| table.rows.iter()
                    .map(|row| format!("| {} |", row.cells.join(" | "))).collect::<Vec<_>>().join("\n");
                for (phase, key) in [(Phase::Given, "given"), (Phase::When, "when"), (Phase::Then, "then")] {
                    if kind == Kind::Spec && phase != Phase::Given {
                        continue;
                    }
                    let from = [&element];
                    let shown: Vec<String> = from.iter()
                        .flat_map(|element| element.steps_of(phase).into_iter().map(|step| &element.steps[step]))
                        .flat_map(|step| [Some(step.text.clone()), step.table.as_ref().map(table)]).flatten().collect();
                    assert_eq!(shown, texts(key), "{at} {key}");
                }
                let cases: Vec<String> = element.examples.iter().map(|examples| table(&examples.table)).collect();
                assert_eq!(cases, texts("examples"), "{at} examples");
                for key in ["criteria", "evidence"] {
                    assert_eq!(element.values(key), texts(key), "{at} {key}");
                }
                if kind == Kind::Scenario {
                    scenarios += 1;
                    let tags: Vec<String> = lines.iter().flat_map(|element| element.tags())
                        .map(|tag| tag.trim_start_matches('@').to_owned()).collect();
                    let known = |name: &str| JUDGMENTS.contains(&name) || model.declared.contains_key(name);
                    let shown: BTreeSet<&str> = tags.iter().map(String::as_str).filter(|tag| known(tag)).collect();
                    let mut methods: BTreeSet<&str> = rule.methods().into_iter().flatten().collect();
                    // The only program there is runs what names none.
                    if model.declared.len() == 1 {
                        methods.retain(|method| shown.contains(method) || !model.declared.contains_key(*method));
                    }
                    assert_eq!(shown, methods, "{at}: methods");
                    let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
                    let shown: BTreeSet<String> = tags.iter().filter_map(|tag| tag.strip_prefix("decision:").map(str::to_owned))
                        .chain(element.values("rests on").into_iter().flat_map(|value| value.split(',')).map(|item| item.trim().trim_matches(['[', ']', '"', '\'']).to_owned()))
                        .filter(|item| !item.is_empty()).map(|item| name(&item)).collect();
                    let linked: BTreeSet<String> = rule.rests_on.iter().map(|link| name(&link.path)).collect();
                    assert_eq!(shown, linked, "{at}: rests on");
                }
            }
        } else if path.ends_with(".md") {
            let sheet = Decision::open(text);
            assert_eq!(&sheet.render(), text, "{path}");
            let found = model.components.values().flat_map(|component| component.decisions.iter()).find(|decision| &decision.loc.file == path);
            if let Some(decision) = found {
                decisions += 1;
                assert_eq!(sheet.title, decision.title, "{path}");
            }
        } else {
            for id in text.lines().filter_map(|line| line.trim().strip_prefix("[machine.")?.strip_suffix(']')) {
                let line = machine::line_of(text, id).expect("its header");
                assert_eq!(machine::id_at(text, line).as_deref(), Some(id), "{path}");
                let sheet = Machine::open(text, id).unwrap_or_else(|| panic!("{path}: {id} has no sheet"));
                assert_eq!(&sheet.render(), text, "{path}: {id}");
                let found = model.components.values().flat_map(|component| component.machines.iter())
                    .find(|machine| machine.id == id && &machine.loc.file == path)
                    .unwrap_or_else(|| panic!("{path}: Probata reads no machine {id}"));
                let states: Vec<(&str, bool, bool)> = sheet.states.iter().map(|state| (state.name.as_str(), state.initial, state.is_final)).collect();
                let read: Vec<(&str, bool, bool)> = found.states.iter().map(|state| (state.id.as_str(), state.initial, state.is_final)).collect();
                assert_eq!(states, read, "{path}: {id}");
                let events: Vec<_> = sheet.events.iter().map(|event| (event.name.as_str(), &event.from, event.to.as_str(), event.guard.as_str())).collect();
                let read: Vec<_> = found.transitions.iter()
                    .map(|event| (event.event.as_str(), &event.from, event.to.as_str(), event.guard.as_deref().unwrap_or_default())).collect();
                assert_eq!(events, read, "{path}: {id}");
            }
        }
    }
    let read: usize = model.components.values().map(|component| component.rules.len() + component.machines.len()).sum();
    let opened: usize = sources.iter().map(|(path, text)| match () {
        () if path.ends_with(".feature") => feature::outline(text).into_iter()
            .filter(|(line, ..)| model.components.values().flat_map(|component| component.rules.iter()).any(|rule| &rule.loc.file == path && rule.loc.line == *line))
            .count(),
        () if path.ends_with(".toml") => text.lines().filter(|line| line.trim().starts_with("[machine.")).count(),
        () => 0,
    }).sum();
    assert_eq!(opened, read, "what Probata reads that no sheet opens");
    assert!(scenarios > 100 && decisions > 10, "{scenarios} scenarios and {decisions} decisions were read");
}
