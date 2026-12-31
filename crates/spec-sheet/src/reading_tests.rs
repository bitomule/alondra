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
                for (phase, key) in [(Phase::Given, "given"), (Phase::When, "when"), (Phase::Then, "then")] {
                    if kind == Kind::Spec && phase != Phase::Given {
                        continue;
                    }
                    let shown: Vec<&str> = element.steps_of(phase).into_iter().map(|step| element.steps[step].text.as_str()).collect();
                    // Probata lists the table of a step as an entry of its own, after the step.
                    let (tables, probata): (Vec<String>, Vec<String>) = texts(key).into_iter().partition(|text| text.starts_with('|'));
                    let cells = element.steps_of(phase).into_iter().filter_map(|step| element.steps[step].table.as_ref()).flat_map(|table| &table.rows).flat_map(|row| &row.cells);
                    for cell in cells {
                        assert!(tables.iter().any(|table| table.contains(cell.as_str())), "{at} {key}: the cell «{cell}» / {tables:?}");
                    }
                    // What the spec above gives comes before the scenario's own.
                    assert!(probata.len() >= shown.len(), "{at} {key}: {shown:?} / {probata:?}");
                    if phase != Phase::Given {
                        assert_eq!(probata.len(), shown.len(), "{at} {key}: {shown:?} / {probata:?}");
                    }
                    for (mine, theirs) in shown.iter().zip(&probata[probata.len() - shown.len()..]) {
                        assert!(theirs.starts_with(mine), "{at} {key}: {mine:?} / {theirs:?}");
                    }
                }
                if let Some(examples) = &element.examples {
                    let cases = texts("examples").join("\n");
                    for cell in examples.table.rows.iter().skip(1).flat_map(|row| &row.cells) {
                        assert!(cases.contains(cell.as_str()), "{at}: the case «{cell}» / {cases}");
                    }
                }
                let criteria = texts("criteria");
                for value in element.values("criteria") {
                    assert!(criteria.iter().any(|found| found == value), "{at}: «{value}» / {criteria:?}");
                }
                if kind == Kind::Scenario {
                    scenarios += 1;
                    let methods: Vec<String> = rule.methods().into_iter().flatten().map(|method| method.to_string()).collect();
                    for tag in element.tags() {
                        let tag = tag.trim_start_matches('@');
                        if JUDGMENTS.contains(&tag) || model.runners.keys().any(|runner| runner == tag) {
                            assert!(methods.iter().any(|method| method == tag), "{at}: @{tag} / {methods:?}");
                        }
                    }
                    let rests = element.tags().into_iter().filter_map(|tag| tag.strip_prefix("@decision:").map(str::to_owned))
                        .chain(element.values("rests on").into_iter().flat_map(|value| value.split(',')).map(|item| item.trim().trim_matches(['[', ']', '"', '\'']).to_owned()))
                        .filter(|item| !item.is_empty());
                    let linked: Vec<String> = rule.rests_on.iter().map(|link| format!("{:?}", link.path)).collect();
                    for rest in rests {
                        let name = rest.rsplit('/').next().unwrap_or_default();
                        assert!(linked.iter().any(|link| link.contains(name)), "{at}: {rest} / {linked:?}");
                    }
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
                let shown: BTreeSet<&str> = sheet.events.iter().map(|event| event.name.as_str()).collect();
                let read: BTreeSet<&str> = found.transitions.iter().map(|transition| transition.event.as_str()).collect();
                assert_eq!(shown, read, "{path}: {id}");
            }
        }
    }
    assert!(scenarios > 100 && decisions > 10, "{scenarios} scenarios and {decisions} decisions were read");
}
