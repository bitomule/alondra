// implements: task-specs-screen
//! What Probata reports on the element of a sheet, in plain words, beside its field and with the
//! ways to put it right.
use alondra_spec_sheet::feature::Phase;
use alondra_spec_help::words as probata_words;

use alondra_spec_help::Problem;
use super::spec_sheet::{step_field, Doc, Fix, Issue, Key, Sheet};

/// The field with no name, over the sheet.
const WHOLE: u16 = u16::MAX;

fn quoted(message: &str) -> Option<&str> {
    message.split('`').nth(1)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = row[j + 1];
            row[j + 1] = (last + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            last = next;
        }
    }
    row[b.len()]
}

fn nearest<'a>(wanted: &str, from: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    from.map(|name| (distance(wanted, name), name)).filter(|(far, name)| *far * 3 <= name.len().max(wanted.len())).min().map(|(_, name)| name)
}

fn words(code: &str, message: &str) -> String {
    probata_words::plain(code, message, crate::i18n::lang()).unwrap_or_else(|| probata_words::problem(code, message, crate::i18n::lang()))
}

/// The lines of the file, from and to, that are the sheet's element.
pub(super) fn of(sheet: &Sheet, problems: &[Problem], warnings: &[Problem], lines: (u32, u32)) -> Vec<Issue> {
    let mine = |found: &&Problem| found.path == sheet.path && (matches!(sheet.doc, Doc::Decision(_)) || (lines.0..=lines.1).contains(&found.line));
    let found = problems.iter().chain(if matches!(sheet.doc, Doc::Machine(_)) { warnings } else { &[] }).filter(mine);
    let mut issues = vec![];
    for problem in found {
        let said = words(&problem.code, &problem.message);
        let issue = issue(sheet, problem, said);
        if let Some(issue) = issue {
            issues.push(issue);
        }
    }
    issues
}

fn issue(sheet: &Sheet, problem: &Problem, said: String) -> Option<Issue> {
    let at = |field: u16, at: Option<Key>, fixes: Vec<(String, Fix)>| Some(Issue { at, field, said: said.clone(), fixes });
    let fix = |label: &str, fix: Fix| (label.to_owned(), fix);
    let message = problem.message.as_str();
    match problem.code.as_str() {
        "P113" if message.contains("`then`") || message.contains("`when`") => {
            let phase = if message.contains("`then`") { Phase::Then } else { Phase::When };
            let field = step_field(phase);
            if sheet.new && !sheet.left.contains(&field) {
                return None;
            }
            let label = if phase == Phase::Then { tr!("Write the outcome", "Escribir el resultado") } else { tr!("Write the action", "Escribir la acción") };
            at(field, None, vec![fix(label, Fix::Write(phase))])
        }
        "P096" if !matches!(sheet.doc, Doc::Decision(_)) && quoted(message).is_some_and(|said| said.starts_with("rests on ")) => {
            let wanted = quoted(message).and_then(|said| said.strip_prefix("rests on "));
            let rests = sheet.rests();
            let index = rests.iter().position(|rest| wanted.is_some_and(|wanted| rest == wanted || wanted.ends_with(&format!("/{rest}"))))
                .or_else(|| rests.iter().position(|rest| sheet.decision_title(rest).is_none()))?;
            let mut fixes = vec![];
            if let Some(id) = nearest(&rests[index], sheet.decisions.iter().map(|(id, _)| id.as_str())) {
                let title = sheet.decision_title(id).unwrap_or_else(|| id.to_owned());
                fixes.push((trf!("Use “{title}”", "Usar «{title}»"), Fix::UseDecision(index, id.to_owned())));
            }
            fixes.push(fix(tr!("Choose another decision", "Elegir otra decisión"), Fix::ChooseDecision(index)));
            fixes.push(fix(tr!("Take it out", "Quitarla"), Fix::DropDecision(index)));
            let said = tr!("There is no decision with that name", "No hay ninguna decisión con ese nombre").to_owned();
            Some(Issue { at: Some(Key::Rest(index)), field: 10, said, fixes })
        }
        "P123" if message.contains("judged") || message.contains("non-empty") => at(8, None, vec![fix(tr!("Write what to look at", "Escribir qué se mira"), Fix::AddCriteria)]),
        "P124" if message.contains("judged") || message.contains("non-empty") => at(9, None, vec![fix(tr!("Write the file", "Escribir el fichero"), Fix::AddEvidence)]),
        "P122" => {
            let name = quoted(message)?.trim_start_matches('<').trim_end_matches('>').to_owned();
            let element = sheet.element()?;
            let step = element.steps.iter().position(|step| step.text.contains(&format!("<{name}>")));
            let field = step.map_or(6, |step| step_field(element.steps[step].phase));
            at(field, step.map(Key::Step), vec![
                fix(tr!("Add the column", "Añadir la columna"), Fix::AddColumn(name.clone())),
                fix(tr!("Take out the < and > signs", "Quitar los signos < y >"), Fix::DropBrackets(name)),
            ])
        }
        "P070" => at(0, Some(Key::Title), vec![fix(tr!("Change the title", "Cambiar el título"), Fix::Focus(Key::Title))]),
        "P065" => at(11, None, vec![fix(tr!("Choose the initial state", "Elegir el estado inicial"), Fix::PickInitial)]),
        "P066" => {
            let Doc::Machine(machine) = &sheet.doc else { return None };
            let name = quoted(message)?;
            let index = machine.events.iter().position(|event| event.to == name)?;
            let mut fixes = vec![];
            if let Some(state) = nearest(name, machine.states.iter().map(|state| state.name.as_str())) {
                let shown = super::spec_sheet::spaced(state);
                fixes.push((trf!("Use “{shown}”", "Usar «{shown}»"), Fix::UseState(index, state.to_owned())));
            }
            fixes.push(fix(tr!("Choose another state", "Elegir otro estado"), Fix::PickTo(index)));
            Some(Issue { at: Some(Key::Event(index, 2)), field: 12, said: said.clone(), fixes })
        }
        "W104" | "W105" => {
            let Doc::Machine(machine) = &sheet.doc else { return None };
            let name = quoted(message)?;
            let index = machine.states.iter().position(|state| state.name == name)?;
            let fixes = if problem.code == "W104" {
                vec![fix(tr!("Add what leads to it", "Añadir lo que lleva a él"), Fix::AddEventTo(name.to_owned())), fix(tr!("Take it out", "Quitarlo"), Fix::RemoveState(index))]
            } else {
                vec![fix(tr!("Add what takes it out of there", "Añadir lo que lo saca de ahí"), Fix::AddEventFrom(name.to_owned())), fix(tr!("Mark that it ends here", "Marcar que termina aquí"), Fix::MarkFinal(index))]
            };
            at(11, Some(Key::State(index)), fixes)
        }
        _ => {
            let field = if matches!(sheet.doc, Doc::Machine(_)) { 11 } else { WHOLE };
            Some(Issue { at: None, field, said, fixes: vec![fix(tr!("See it in the text", "Verlo en el texto"), Fix::ViewText(problem.line))] })
        }
    }
}
