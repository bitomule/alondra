use super::*;
use crate::model_label::model_name;

fn valid(extra: &str) -> String {
    format!("format = 1\nrevision = 3\n{extra}")
}

const NOVA: &str = "[[model]]\nid = \"claude/claude-nova-9\"\nname = \"Nova Nine\"\nprice = { input = 2, output = 10 }\n";

// spec: model-catalog/catalog/published-file-is-valid [unit]
#[test]
fn the_catalog_of_the_repository_is_accepted_and_ships_inside_alondra() {
    let published = include_str!("../../../catalog/models.toml");
    let catalog = parse(published.as_bytes()).unwrap();
    assert!(published.contains("\nformat = 1\n"));
    assert!(catalog.revision >= 1 && !catalog.models.is_empty());
    assert!(published.len() <= MAX_BYTES);
    assert_eq!(shipped(), catalog);
}

// spec: model-catalog/catalog/invalid-catalog-is-refused [unit]
#[test]
fn an_invalid_catalog_is_refused_with_a_reason_that_names_what_is_wrong() {
    assert!(parse(valid(NOVA).as_bytes()).is_ok());
    let priced = |price: &str| valid(&NOVA.replace("{ input = 2, output = 10 }", price));
    let named = |name: &str| valid(&NOVA.replace("\"Nova Nine\"", name));
    for (catalog, named_in_reason) in [
        (priced("{ input = -1, output = 10 }"), "claude-nova-9"),
        (priced("{ input = 2, output = 0 }"), "claude-nova-9"),
        (valid(&NOVA.repeat(2)), "claude-nova-9"),
        (named(&format!("\"{}\"", "n".repeat(41))), "claude-nova-9"),
        (named("\"Nova\\nNine\""), "claude-nova-9"),
        (valid(&format!("{NOVA}requires = \"soon\"\n")), "claude-nova-9"),
        (valid(&format!("{NOVA}[[broken]]\nprogram = \"other\"\nversion = \"1.0.0\"\n")), "other"),
        (format!("format = 1\n{NOVA}"), "revision"),
    ] {
        let reason = parse(catalog.as_bytes()).unwrap_err().to_string();
        assert!(reason.contains(named_in_reason), "{reason:?} names {named_in_reason}");
    }
}

// spec: model-catalog/catalog/later-fields-are-ignored [unit]
#[test]
fn a_field_this_alondra_does_not_know_is_ignored() {
    let catalog = parse(valid(&format!("later = true\n{NOVA}colour = \"blue\"\n")).as_bytes()).unwrap();
    let nova = catalog.model(Provider::Claude, "claude-nova-9").unwrap();
    assert_eq!(nova.name.as_deref(), Some("Nova Nine"));
    assert_eq!(nova.price.map(|price| (price.input, price.output)), Some((2.0, 10.0)));
}

#[test]
fn a_later_format_and_a_cut_file_are_told_apart() {
    assert_eq!(parse(b"format = 2\nrevision = 9\n"), Err(CatalogError::NewerFormat(2)));
    assert!(matches!(parse(&valid(NOVA).as_bytes()[..60]), Err(CatalogError::Unreadable(_))));
}

// spec: model-catalog/catalog/special-name-first [unit]
#[test]
fn a_model_reads_with_its_special_name_or_the_one_its_id_gives() {
    let mut catalog = shipped();
    catalog.models.extend(parse(valid(NOVA).as_bytes()).unwrap().models);
    set_current(catalog);
    for (id, name) in [
        ("claude-nova-9", "Nova Nine"),
        ("claude-nova-9[1m]", "Nova Nine"),
        ("claude-opus-5-6", "Opus 5.6"),
        ("claude-opus-5-7", "Opus 5.7"),
        ("codex/gpt-6.1-sol", "GPT-6.1 Sol"),
    ] {
        assert_eq!(model_name(id), name, "{id}");
        assert_eq!(crate::model_label::launched_model_label(id.trim_start_matches("codex/")), if id.starts_with("codex/") { "Gpt-6.1-sol".to_owned() } else { name.to_owned() }, "{id}");
    }
}
