use super::*;
use crate::model_catalog::{parse, shipped};

fn price(input: f64, output: f64) -> Price {
    Price { input, output, cache_read: None, cache_write: None }
}

fn list(entries: &[(&str, Maker, f64)]) -> PriceList {
    PriceList(entries.iter().map(|(id, maker, input)| ((*id).to_owned(), Listed { maker: *maker, price: price(*input, 9.0) })).collect())
}

fn catalog_pricing(id: &str, input: f64) -> Catalog {
    parse(format!("format = 1\nrevision = 2\n[[model]]\nid = \"{id}\"\nprice = {{ input = {input}, output = 9 }}\n").as_bytes()).unwrap()
}

fn entry(maker: &str, fields: &str) -> String {
    format!("{{\"litellm_provider\":\"{maker}\",\"mode\":\"chat\",{fields}}}")
}

const GOOD: &str = "\"input_cost_per_token\":2e-6,\"output_cost_per_token\":1e-5";

// spec: model-catalog/prices/first-that-exists [unit]
#[test]
fn the_first_price_that_exists_is_used() {
    let none = parse(b"format = 1\nrevision = 1\n[[model]]\nid = \"codex/gpt-9-other\"\n").unwrap();
    let corrected = catalog_pricing("codex/gpt-9-nova", 2.0);
    let yours = BTreeMap::from([("codex/gpt-9-nova".to_owned(), price(1.0, 9.0))]);
    let litellm = list(&[("gpt-9-nova", Maker::Openai, 3.0)]);
    for (book, catalog, used, source) in [
        (PriceBook { user: yours, listed: litellm.clone() }, &corrected, 1.0, PriceSource::Yours),
        (PriceBook { user: Default::default(), listed: litellm.clone() }, &corrected, 2.0, PriceSource::Corrected),
        (PriceBook { user: Default::default(), listed: litellm }, &none, 3.0, PriceSource::Litellm),
    ] {
        let (found, from) = book.price(catalog, Provider::Codex, "gpt-9-nova").unwrap();
        assert_eq!((found.input, from), (used, source));
    }
    let (_, from) = PriceBook::default().price(&none, Provider::Codex, "gpt-6.1-sol").unwrap();
    assert_eq!(from, PriceSource::Shipped);
}

// spec: model-catalog/prices/exact-version-only [unit]
#[test]
fn a_price_is_never_taken_from_another_version() {
    let book = PriceBook { user: Default::default(), listed: list(&[("gpt-6.1-sol", Maker::Openai, 2.0), ("claude-opus-5-6", Maker::Anthropic, 4.0)]) };
    let priced = |provider, model| book.price(&parse(b"format = 1\nrevision = 1\n[[model]]\nid = \"codex/x\"\n").unwrap(), provider, model).map(|(price, _)| price.input);
    assert_eq!(priced(Provider::Codex, "gpt-6.1-sol"), Some(2.0));
    assert_eq!(priced(Provider::Codex, "gpt-7"), None);
    assert_eq!(priced(Provider::Claude, "claude-opus-5-6[1m]"), Some(4.0));
    assert_eq!(priced(Provider::Claude, "claude-opus-5-7"), None);
}

// spec: model-catalog/prices/only-the-three-providers [unit]
#[test]
fn only_the_models_of_the_three_providers_are_kept() {
    let published = format!(
        "{{\"claude-opus-5-6\":{},\"gpt-6.1-sol\":{},\"gemini/gemini-4-argon\":{},\"kyma/gemini-4-argon\":{},\"mistral-large\":{},\"sample_spec\":{{}}}}",
        entry("anthropic", GOOD), entry("openai", GOOD), entry("gemini", GOOD), entry("kyma", GOOD), entry("mistral", GOOD),
    );
    let kept = PriceList::from_litellm(published.as_bytes()).unwrap();
    assert_eq!(kept.0.keys().map(String::as_str).collect::<Vec<_>>(), ["claude-opus-5-6", "gemini-4-argon", "gpt-6.1-sol"]);
    assert_eq!(PriceList::from_saved(&serde_json::to_vec(&kept).unwrap()), Some(kept));
}

// spec: model-catalog/prices/claude-through-antigravity [unit]
#[test]
fn a_model_antigravity_offers_takes_the_public_price_of_its_maker() {
    let book = PriceBook { user: Default::default(), listed: list(&[("claude-opus-5-6", Maker::Anthropic, 4.0), ("gemini-4-argon", Maker::Gemini, 7.0)]) };
    let priced = |model| book.price(&shipped(), Provider::Antigravity, model).map(|(price, source)| (price.input, source));
    assert_eq!(priced("claude-opus-5-6"), Some((4.0, PriceSource::Litellm)));
    assert_eq!(priced("gemini-4-argon"), Some((7.0, PriceSource::Litellm)));
}

// spec: model-catalog/prices/bad-entry-is-skipped [unit]
#[test]
fn a_price_that_makes_no_sense_is_skipped_and_the_rest_used() {
    for fault in [
        "\"input_cost_per_token\":-1e-6,\"output_cost_per_token\":1e-5",
        "\"input_cost_per_token\":1e-6,\"output_cost_per_token\":\"free\"",
        "\"input_cost_per_token\":1e-6",
        "\"input_cost_per_token\":1.5e-3,\"output_cost_per_token\":1e-5",
    ] {
        let published = format!("{{\"gpt-9-nova\":{},\"gpt-6.1-sol\":{}}}", entry("openai", fault), entry("openai", GOOD));
        let book = PriceBook { user: Default::default(), listed: PriceList::from_litellm(published.as_bytes()).unwrap() };
        let catalog = shipped();
        assert_eq!(book.price(&catalog, Provider::Codex, "gpt-6.1-sol").map(|(price, source)| (price.input, source)), Some((2.0, PriceSource::Litellm)));
        assert_eq!(book.price(&catalog, Provider::Codex, "gpt-9-nova"), None, "{fault}");
    }
}

// spec: model-catalog/prices/no-cache-price [unit]
#[test]
fn cache_tokens_with_no_price_of_their_own_cost_as_input() {
    let tokens = Tokens { input: 0, output: 0, cache_read: 1_000_000, cache_write: 1_000_000 };
    assert_eq!(price(2.0, 10.0).cost_micros(tokens), 4_000_000);
}

#[test]
fn a_dated_claude_model_takes_the_price_of_its_version() {
    let book = PriceBook { user: Default::default(), listed: list(&[("claude-nova-9", Maker::Anthropic, 3.0)]) };
    assert_eq!(book.price(&shipped(), Provider::Claude, "claude-nova-9-20261201").map(|(price, _)| price.input), Some(3.0));
}

#[test]
fn the_user_file_keeps_valid_prices_and_says_each_mistake() {
    let user = UserModels::parse("update_automatically = false\n[prices.\"codex/gpt-a\"]\ninput = 1.5\noutput = 8\n[prices.\"codex/gpt-b\"]\ninput = -1\noutput = 8\n[prices.\"codex/gpt-c\"]\ninput = 1\n");
    assert!(!user.update_automatically);
    assert_eq!(user.prices.keys().map(String::as_str).collect::<Vec<_>>(), ["codex/gpt-a"]);
    assert_eq!(user.mistakes, [
        UserMistake::NotPositive { model: "codex/gpt-b".into(), field: "input".into() },
        UserMistake::Missing { model: "codex/gpt-c".into(), field: "output".into() },
    ]);
    let broken = UserModels::parse("update_automatically = false\nnot toml here");
    assert_eq!((broken.update_automatically, broken.mistakes), (false, vec![UserMistake::Unreadable]));
    assert_eq!(UserModels::parse(""), UserModels::default());
}

#[test]
fn the_switch_is_written_without_touching_the_rest_of_the_file() {
    let file = "# my prices\n[prices.\"codex/gpt-a\"]\ninput = 1.5 # agreed\noutput = 8\n";
    let off = with_switch(file, false);
    assert_eq!(off, format!("update_automatically = false\n{file}"));
    assert_eq!(with_switch(&off, true), format!("update_automatically = true\n{file}"));
    assert_eq!(with_switch("", false), "update_automatically = false\n");
}
