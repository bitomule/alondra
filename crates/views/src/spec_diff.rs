// implements: task-specs-screen
//! The unified diff of a changed spec file, worked out by the daemon so no client compares texts.
use super::{text::t, Lang, MapDiff, MapDiffKind, MapDiffLine};

/// Unchanged lines shown before and after a change.
const CONTEXT: usize = 3;
/// Past this many pairs of lines, the changed middle is shown as all old then all new.
const COMPARED_MAX: usize = 4_000_000;

fn kinds<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(MapDiffKind, &'a str)> {
    let same_start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let same_end = before[same_start..].iter().rev().zip(after[same_start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let old = &before[same_start..before.len() - same_end];
    let new = &after[same_start..after.len() - same_end];
    let mut out: Vec<_> = before[..same_start].iter().map(|line| (MapDiffKind::Context, *line)).collect();
    if old.len().saturating_mul(new.len()) > COMPARED_MAX {
        out.extend(old.iter().map(|line| (MapDiffKind::Removed, *line)));
        out.extend(new.iter().map(|line| (MapDiffKind::Added, *line)));
    } else {
        // common[i][j]: the longest run of lines `old[i..]` and `new[j..]` share, in order.
        let width = new.len() + 1;
        let mut common = vec![0u32; (old.len() + 1) * width];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                common[i * width + j] = if old[i] == new[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < old.len() || j < new.len() {
            if i < old.len() && j < new.len() && old[i] == new[j] {
                out.push((MapDiffKind::Context, old[i]));
                i += 1;
                j += 1;
            } else if i < old.len() && (j == new.len() || common[(i + 1) * width + j] >= common[i * width + j + 1]) {
                out.push((MapDiffKind::Removed, old[i]));
                i += 1;
            } else {
                out.push((MapDiffKind::Added, new[j]));
                j += 1;
            }
        }
    }
    out.extend(before[before.len() - same_end..].iter().map(|line| (MapDiffKind::Context, *line)));
    out
}

/// The diff between two versions of a file, `None` for a file that is not there; nothing when no
/// line differs.
pub(super) fn diff(before: Option<&str>, after: Option<&str>, lang: Lang) -> Option<MapDiff> {
    fn lines(text: Option<&str>) -> Vec<&str> {
        text.map(|text| text.lines().collect()).unwrap_or_default()
    }
    let all = kinds(&lines(before), &lines(after));
    let changed: Vec<usize> = all.iter().enumerate().filter(|(_, (kind, _))| *kind != MapDiffKind::Context).map(|(at, _)| at).collect();
    if changed.is_empty() {
        return None;
    }
    let mut out = vec![];
    let mut shown_until = 0;
    for at in changed {
        let from = at.saturating_sub(CONTEXT).max(shown_until);
        let to = (at + CONTEXT + 1).min(all.len());
        if from >= to {
            continue;
        }
        if !out.is_empty() && from > shown_until {
            out.push(MapDiffLine { kind: MapDiffKind::Gap, symbol: "⋯".into(), text: String::new() });
        }
        out.extend(all[from..to].iter().map(|(kind, text)| {
            let symbol = match kind {
                MapDiffKind::Added => "+",
                MapDiffKind::Removed => "−",
                _ => " ",
            };
            MapDiffLine { kind: *kind, symbol: symbol.into(), text: (*text).to_owned() }
        }));
        shown_until = to;
    }
    Some(MapDiff { label: t!(lang, "Diff", "Diff").into(), lines: out })
}

/// What a changed file loses, each line after «-», and gains, each after «+», with the unchanged
/// lines around them. A file whose lines are the same is given whole.
pub(super) fn changed_lines(before: &str, after: &str, lang: Lang) -> String {
    let Some(found) = diff(Some(before), Some(after), lang) else { return after.to_owned() };
    found.lines.into_iter().map(|line| match line.kind {
        MapDiffKind::Removed => format!("-{}", line.text),
        _ => format!("{}{}", line.symbol, line.text),
    }).collect::<Vec<_>>().join("\n")
}
