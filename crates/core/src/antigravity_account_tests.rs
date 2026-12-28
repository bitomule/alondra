use super::*;
use crate::accounts::{AccountChange, AccountId, AccountKey, AccountsConfig, Provider, provider_folder};
use serde_json::json;

#[path = "antigravity_account_tests/antigravity_accounts_tests.rs"]
mod antigravity_accounts_tests;
#[path = "antigravity_account_tests/antigravity_keys_tests.rs"]
mod antigravity_keys_tests;
#[path = "antigravity_account_tests/antigravity_sessions_tests.rs"]
mod antigravity_sessions_tests;
#[path = "antigravity_account_tests/antigravity_usage_tests.rs"]
mod antigravity_usage_tests;

fn inherited() -> BTreeMap<String, String> {
    [
        ("PATH", "/usr/bin:/bin"), ("USER", "ana"), ("LOGNAME", "ana"), ("LANG", "es_ES.UTF-8"),
        ("GEMINI_API_KEY", "inherited-key"), ("GOOGLE_API_KEY", "inherited-cloud-key"), ("GOOGLE_APPLICATION_CREDENTIALS", "/Users/ana/sa.json"),
        ("GOOGLE_CLOUD_PROJECT", "other-project"), ("GOOGLE_CLOUD_LOCATION", "us-east1"), ("GOOGLE_CLOUD_QUOTA_PROJECT", "other-quota"),
        ("GOOGLE_GENAI_USE_VERTEXAI", "true"), ("AGY_ADC_AUTH", "true"), ("GOOGLE_GEMINI_BASE_URL", "https://example.org"),
        ("GEMINI_HOME", "/Users/ana/elsewhere"), ("OPENAI_API_KEY", "not-for-agy"), ("CLAUDE_CONFIG_DIR", "/Users/ana/.claude-work"),
    ].into_iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect()
}
