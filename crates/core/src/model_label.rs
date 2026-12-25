use crate::model_catalog::Catalog;

pub fn model_label(id: &str) -> String {
    let base = id.split('[').next().unwrap_or(id);
    let Some(rest) = base.strip_prefix("claude-") else {
        return id.to_owned();
    };
    let mut parts: Vec<&str> = rest.split('-').collect();
    if parts.last().is_some_and(|part| part.len() == 8 && part.bytes().all(|byte| byte.is_ascii_digit())) {
        parts.pop();
    }
    let Some((family, version)) = parts.split_first() else {
        return id.to_owned();
    };
    let family_ok = !family.is_empty() && family.bytes().all(|byte| byte.is_ascii_lowercase());
    let version_ok = !version.is_empty() && version.iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    if !family_ok || !version_ok {
        return id.to_owned();
    }
    let mut name = family.to_string();
    name[..1].make_ascii_uppercase();
    format!("{name} {}", version.join("."))
}

/// The family a model id or Claude Code alias belongs to: `sonnet` for `claude-sonnet-5-5`,
/// `sonnet[1m]` and `sonnet`.
pub fn model_family(id: &str) -> String {
    let base = id.split('[').next().unwrap_or(id).trim().to_ascii_lowercase();
    match base.strip_prefix("claude-") {
        Some(rest) => rest.split('-').next().unwrap_or(rest).to_owned(),
        None => base,
    }
}

/// A model as the user reads it: a full id as `model_label` shows it, an alias capitalised.
pub fn launched_model_label(model: &str) -> String {
    launched_model_label_in(&crate::model_catalog::current(), model)
}

fn launched_model_label_in(catalog: &Catalog, model: &str) -> String {
    if let Some(name) = catalog.special_name(model) {
        return name;
    }
    if model.starts_with("claude-") {
        return model_label(model);
    }
    let mut name = model.split('[').next().unwrap_or(model).to_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

/// A model of any provider as a task names it: `Opus 5.6`, `Opus` while no version is known,
/// `GPT-5.5 Codex`.
pub fn model_name(model: &str) -> String {
    model_name_in(&crate::model_catalog::current(), model)
}

/// [`model_name`] with the special names of `catalog`, whichever one the process has in use.
pub fn model_name_in(catalog: &Catalog, model: &str) -> String {
    if let Some(name) = catalog.special_name(model) {
        return name;
    }
    let model = model.split_once('/').filter(|(provider, _)| matches!(*provider, "claude" | "codex" | "antigravity")).map_or(model, |(_, bare)| bare);
    if model.starts_with("claude-") || !model.contains(['-', '.']) {
        return launched_model_label_in(catalog, model);
    }
    let Some(rest) = model.strip_prefix("gpt-") else { return model.to_owned() };
    let mut parts = rest.split('-');
    let version = format!("GPT-{}", parts.next().unwrap_or_default());
    parts.fold(version, |name, part| format!("{name} {}", launched_model_label_in(catalog, part)))
}

/// The key a model is counted under: its id without the context suffix or the release date, and a
/// Claude one without its provider.
pub fn version_key(model: &str) -> String {
    let base = model.split('[').next().unwrap_or(model).trim();
    let base = base.strip_prefix("claude/").unwrap_or(base);
    match base.rsplit_once('-') {
        Some((id, date)) if base.starts_with("claude-") && date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()) => id.to_owned(),
        _ => base.to_owned(),
    }
}

/// Whether a key is a Claude family or alias, which says no version.
pub fn is_unversioned(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::{is_unversioned, launched_model_label, model_family, model_label, model_name, version_key};

    #[test]
    fn names_and_keys_keep_the_version() {
        for (id, key, name) in [
            ("claude-sonnet-5-6[1m]", "claude-sonnet-5-6", "Sonnet 5.6"),
            ("claude-haiku-4-5-20251001", "claude-haiku-4-5", "Haiku 4.5"),
            ("claude/opus", "opus", "Opus"),
            ("codex/gpt-6.1-sol", "codex/gpt-6.1-sol", "GPT-6.1 Sol"),
            ("gpt-5.5-codex", "gpt-5.5-codex", "GPT-5.5 Codex"),
        ] {
            assert_eq!((version_key(id).as_str(), model_name(id).as_str()), (key, name), "{id}");
        }
        assert!(is_unversioned("opus"));
        assert!(!is_unversioned("claude-opus-5-5"));
    }


    #[test]
    fn families_ignore_version_and_context_suffix() {
        for (id, family) in [("claude-sonnet-5-5", "sonnet"), ("claude-opus-5-5[1m]", "opus"), ("sonnet", "sonnet"), ("Opus[1m]", "opus"), ("gpt-5", "gpt-5")] {
            assert_eq!(model_family(id), family, "{id}");
        }
    }

    #[test]
    fn launched_models_read_as_names() {
        assert_eq!(launched_model_label("sonnet"), "Sonnet");
        assert_eq!(launched_model_label("claude-opus-5-5"), "Opus 5.5");
    }

    #[test]
    fn known_ids_read_as_family_and_version() {
        assert_eq!(model_label("claude-sonnet-5-5"), "Sonnet 5.5");
        assert_eq!(model_label("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_label("claude-opus-5-5[1m]"), "Opus 5.5");
        assert_eq!(model_label("claude-haiku-4-5-20251001"), "Haiku 4.5");
        assert_eq!(model_label("claude-fable-5-1"), "Fable 5.1");
        assert_eq!(model_label("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(model_label("claude-opus-5"), "Opus 5");
    }

    #[test]
    fn unknown_ids_are_shown_as_they_are() {
        assert_eq!(model_label("gpt-5"), "gpt-5");
        assert_eq!(model_label("claude-"), "claude-");
        assert_eq!(model_label("claude-sonnet"), "claude-sonnet");
        assert_eq!(model_label("claude-3-5-sonnet"), "claude-3-5-sonnet");
    }
}
