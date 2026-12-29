// implements: card-reading
//! The parts of a plan as its card tells them: what it opens with, what its agent chose without
//! asking, what will be done and the details after the last point of the checklist. Only the
//! structure of the Markdown is read, never its words.
use crate::checklist::task_text;

const CHOICES_MARKER: &str = "[!IMPORTANT]";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlanParts {
    pub opening: String,
    pub choices: Option<PlanChoices>,
    pub work: String,
    pub details: Vec<PlanDetail>,
}

/// The list inside the first callout of the plan that holds one.
#[derive(Debug, PartialEq, Eq)]
pub struct PlanChoices {
    pub markdown: String,
    pub count: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PlanDetail {
    pub title: String,
    pub markdown: String,
}

pub fn plan_parts(plan: &str) -> PlanParts {
    let mut lines: Vec<&str> = plan.lines().collect();
    let choices = take_choices(&mut lines);
    let fenced = fenced_lines(&lines);
    let tasks: Vec<usize> = (0..lines.len()).filter(|&at| !fenced[at] && task_text(lines[at].trim_start()).is_some()).collect();
    let (Some(&first), Some(&last)) = (tasks.first(), tasks.last()) else {
        return PlanParts { opening: joined(&lines), choices, ..PlanParts::default() };
    };
    let headings: Vec<(usize, usize)> = (0..lines.len()).filter(|&at| !fenced[at])
        .filter_map(|at| heading_level(lines[at]).map(|level| (at, level))).collect();
    let mut work = first;
    for &(at, _) in headings.iter().rev().filter(|(at, _)| *at < first) {
        if work != first && lines[at + 1..work].iter().any(|line| !line.trim().is_empty()) {
            break;
        }
        work = at;
    }
    let mut details = vec![];
    let mut open: Option<(usize, usize)> = None;
    let mut end = lines.len();
    for &(at, level) in headings.iter().filter(|(at, _)| *at > last) {
        match open {
            Some((_, current)) if level > current => continue,
            Some((from, _)) => details.push(detail(&lines[from..at])),
            None => end = at,
        }
        open = Some((at, level));
    }
    if let Some((from, _)) = open {
        details.push(detail(&lines[from..]));
    }
    PlanParts { opening: joined(&lines[..work]), choices, work: joined(&lines[work..end]), details }
}

fn detail(section: &[&str]) -> PlanDetail {
    let title = section[0].trim().trim_start_matches('#').trim_end_matches('#').trim().to_owned();
    let body = joined(&section[1..]);
    PlanDetail { markdown: if body.is_empty() { title.clone() } else { body }, title }
}

fn joined(lines: &[&str]) -> String {
    let from = lines.iter().position(|line| !line.trim().is_empty()).unwrap_or(lines.len());
    let to = lines.iter().rposition(|line| !line.trim().is_empty()).map_or(from, |at| at + 1);
    lines[from..to].join("\n")
}

fn fenced_lines(lines: &[&str]) -> Vec<bool> {
    let mut fence: Option<&str> = None;
    lines.iter().map(|line| {
        let line = line.trim_start();
        match fence {
            Some(marker) => {
                if line.starts_with(marker) {
                    fence = None;
                }
                true
            }
            None => {
                fence = ["```", "~~~"].into_iter().find(|marker| line.starts_with(marker));
                fence.is_some()
            }
        }
    }).collect()
}

fn heading_level(line: &str) -> Option<usize> {
    let line = line.trim_end();
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
}

/// A line of a quote without its mark, keeping the indentation inside it.
fn quoted(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn is_top_item(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = if digits > 0 { line[digits..].strip_prefix(['.', ')']) } else { line.strip_prefix(['-', '*', '+']) };
    rest.is_some_and(|rest| rest.starts_with(' '))
}

fn take_choices(lines: &mut Vec<&str>) -> Option<PlanChoices> {
    let fenced = fenced_lines(lines);
    let mut at = 0;
    while at < lines.len() {
        if fenced[at] || quoted(lines[at]).is_none() {
            at += 1;
            continue;
        }
        let end = at + lines[at..].iter().take_while(|line| quoted(line).is_some()).count();
        if quoted(lines[at]).is_some_and(|first| first.trim() == CHOICES_MARKER) {
            let inside: Vec<&str> = lines[at + 1..end].iter().filter_map(|line| quoted(line)).collect();
            let count = inside.iter().filter(|line| is_top_item(line)).count();
            if count > 0 {
                let markdown = joined(&inside);
                lines.drain(at..end);
                return Some(PlanChoices { markdown, count });
            }
        }
        at = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "Long code is shown shortened.\n\nToday it opens blank.\n\n> [!IMPORTANT]\n> - Long means over 100 lines\n> - The card shows 30 lines\n\n## What will be done\n\n- [ ] One\n- [ ] Two\n\n## How\n\nWith care.\n\n### Inside\n\nMore.\n\n## Limits\n\n- None";

    // spec: card-reading/plan-detail [unit]
    #[test]
    fn a_plan_parts_into_opening_choices_work_and_details() {
        let parts = plan_parts(PLAN);
        assert_eq!(parts.opening, "Long code is shown shortened.\n\nToday it opens blank.");
        assert_eq!(parts.choices.map(|choices| (choices.count, choices.markdown)), Some((2, "- Long means over 100 lines\n- The card shows 30 lines".to_owned())));
        assert_eq!(parts.work, "## What will be done\n\n- [ ] One\n- [ ] Two");
        let titles: Vec<&str> = parts.details.iter().map(|detail| detail.title.as_str()).collect();
        assert_eq!(titles, ["How", "Limits"]);
        assert_eq!(parts.details[0].markdown, "With care.\n\n### Inside\n\nMore.");
    }

    // spec: card-reading/plan-detail [unit]
    
    // spec: card-reading/plan-detail/a-plan-in-phases-folds-only-what-follows-its-last-point [unit]
    #[test]
    fn a_plan_in_phases_folds_only_what_follows_its_last_point() {
        let parts = plan_parts("## Phase 1\n\n- [ ] a\n- [ ] b\n\n## Phase 2\n\nThen.\n\n- [ ] c\n- [ ] d\n\n## Limits\n\n- x");
        assert!(parts.opening.is_empty());
        assert!(parts.work.contains("## Phase 2") && parts.work.ends_with("- [ ] d"));
        assert_eq!(parts.details.len(), 1);
    }

    // spec: card-reading/plan-detail [unit]
    
    // spec: card-reading/plan-detail/a-callout-with-no-list-or-a-second-one-stays-in-the-text-of-the-plan [unit]
    #[test]
    fn a_callout_without_a_list_or_a_second_one_stays_in_the_text() {
        let only_words = plan_parts("> [!IMPORTANT]\n> Careful.\n\n- [ ] a");
        assert!(only_words.choices.is_none() && only_words.opening.contains("Careful."));
        let two = plan_parts("> [!IMPORTANT]\n> - first\n\nBetween.\n\n> [!IMPORTANT]\n> - second\n\n- [ ] a");
        assert_eq!(two.choices.map(|choices| choices.count), Some(1));
        assert!(two.opening.contains("> - second"));
    }
}
