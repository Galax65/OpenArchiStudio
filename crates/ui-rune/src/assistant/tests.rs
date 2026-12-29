//! The Assistant's state with no window and no network: the key and what is kept of it, the agreement, the counts by project, and what
//! `settings.json` holds of it.

use openarchistudio_assistant::{Provider, Usage, seal};
use rune::TextEdit;
use serde_json::json;

use super::*;

const KEY: &str = "sk-test-0123456789abcdef";

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("openarchistudio-rune-assistant-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

#[test]
fn a_secret_prints_as_nothing_and_a_count_has_its_thousands_told_apart() {
    assert_eq!(format!("{:?}", Secret(KEY.into())), "Secret(..)");
    assert_eq!(format!("{:?}", Secret::default()), "Secret(none)");
    assert_eq!(
        (grouped(0), grouped(999), grouped(1_000), grouped(1_234_567)),
        ("0".into(), "999".into(), "1,000".into(), "1,234,567".into())
    );
}

#[test]
fn a_provider_chosen_brings_its_model_and_the_environments_key_comes_before_the_typed_one() {
    let mut s = State::default();
    assert_eq!((s.provider, s.model_id()), (Provider::Anthropic, Provider::Anthropic.default_model()));
    s.choose_provider(Provider::OpenAi);
    assert_eq!(s.model_id(), Provider::OpenAi.default_model());
    s.choose_model("gpt-5.5");
    s.choose_provider(Provider::OpenAi);
    assert_eq!(s.model_id(), "gpt-5.5", "the same provider again changes nothing");

    s.env = |_| None;
    s.key = TextEdit::new(format!("  {KEY} "));
    assert_eq!(s.key(), KEY, "the typed key, without its spaces");
    s.env = |name| (name == "OPENAI_API_KEY").then(|| "sk-from-the-environment-0123".to_string());
    assert_eq!(s.key(), "sk-from-the-environment-0123");
    assert!(s.env_key().is_some());
    s.choose_provider(Provider::Gemini);
    assert!(s.env_key().is_none(), "another provider's variable");
}

#[test]
fn nothing_goes_out_without_a_network_a_model_and_a_key_and_the_panel_says_which_is_missing() {
    let mut s = State { env: |_| None, ..State::default() };
    assert!(s.unready().is_some_and(|w| w.contains("network")));
    s.attach(std::sync::Arc::new(openarchistudio_assistant::testing::Fake::default()));
    assert!(s.unready().is_some_and(|w| w.contains("API key")));
    s.key = TextEdit::new(KEY);
    assert!(s.unready().is_none());
    s.model = TextEdit::new("not a model");
    assert!(s.unready().is_some_and(|w| w.contains("model id")));
}

#[test]
fn the_store_keeps_keys_separate_for_each_provider() {
    let mut s = State { env: |_| None, ..State::default() };
    s.key = TextEdit::new(KEY);
    s.key_edited();
    assert!(s.vault.records.get(s.provider).is_none(), "nothing kept until Remember");
    s.set_remember(true);
    assert!(s.vault.records.get(s.provider).is_none());
    s.save_key();
    let reference = s.vault.records.get(s.provider).expect("reference");
    assert!(!reference.contains(KEY) && reference.starts_with("os1:"));
    assert!(s.vault.key_saved);
    s.set_remember(false);
    assert!(s.vault.records.get(s.provider).is_none() && !s.vault.key_saved);

    s.set_remember(true);
    s.save_key();
    s.choose_provider(Provider::OpenAi);
    assert!(s.key().is_empty() && !s.vault.remember);
    s.choose_provider(Provider::Anthropic);
    let kept = s.stored();
    let mut fresh = State { env: |_| None, ..State::default() };
    fresh.restore(kept);
    assert_eq!(fresh.key(), KEY);
    assert!(fresh.vault.remember && !fresh.vault.protect);
}

#[test]
fn a_key_under_a_passphrase_comes_back_locked_and_only_its_passphrase_opens_it() {
    let mut s = State { env: |_| None, ..State::default() };
    s.key = TextEdit::new(KEY);
    s.set_remember(true);
    s.set_protect(true);
    assert!(!s.can_save_key(), "no passphrase yet");
    s.passphrase = TextEdit::new("short");
    assert!(!s.can_save_key(), "too short");
    s.passphrase = TextEdit::new("a long enough passphrase");
    assert!(s.can_save_key());
    s.save_key();
    assert!(s.vault.key_saved && s.vault.problem.is_none() && s.passphrase.text.is_empty(), "the passphrase is gone once used");
    let sealed = s.vault.records.get(s.provider).expect("sealed");
    assert!(seal::well_formed(sealed) && !sealed.contains(KEY));

    let mut fresh = State { env: |_| None, ..State::default() };
    fresh.restore(s.stored());
    assert!(fresh.locked() && fresh.key.text.is_empty() && fresh.vault.remember && fresh.vault.protect);
    fresh.passphrase = TextEdit::new("not the passphrase");
    fresh.unlock();
    assert!(fresh.vault.problem.is_some() && fresh.locked() && fresh.passphrase.text.is_empty());
    fresh.passphrase = TextEdit::new("a long enough passphrase");
    fresh.unlock();
    assert!(fresh.vault.problem.is_none() && !fresh.locked());
    assert_eq!(fresh.key(), KEY);
    fresh.forget();
    assert!(fresh.vault.records.get(fresh.provider).is_none() && !fresh.vault.remember);
}

#[test]
fn tokens_are_counted_by_project_a_hundred_apart_and_reset_by_project_or_all() {
    let mut s = State::default();
    let used = |n: u64| Usage { input: n, output: n / 2 };
    s.add_usage("/a.arch".into(), used(10));
    s.add_usage("/a.arch".into(), used(20));
    s.add_usage("/b.arch".into(), used(4));
    assert_eq!((s.usage_of().input, s.usage_of().output), (34, 17));
    s.usage_filter = Some("/a.arch".into());
    assert_eq!(s.usage_of().input, 30);
    s.reset_usage();
    assert!(s.usage_filter.is_none() && !s.usage.contains_key("/a.arch") && s.usage.contains_key("/b.arch"));
    s.reset_usage();
    assert!(s.usage.is_empty());
    for i in 0..MAX_PROJECTS + 20 {
        s.add_usage(format!("/p{i}.arch"), used(2));
    }
    assert_eq!(s.usage.len(), MAX_PROJECTS + 1, "a hundred told apart, the rest counted together");
    assert_eq!(s.usage_of().input, 2 * (MAX_PROJECTS as u64 + 20));
}

#[test]
fn settings_json_keeps_the_assistants_part_beside_the_rest_and_reads_what_is_hostile_kindly() {
    let dir = folder("persist");
    let path = dir.join("settings.json");
    std::fs::write(&path, json!({"language": "pt", "assistant": {"extra": 1}}).to_string()).expect("a file");
    let kept = Stored {
        provider: Provider::Gemini,
        model: "gemini-3.5-flash".into(),
        keys: openarchistudio_assistant::credentials::Records::from_settings(
            &json!({"keys":{"gemini": "os1:0123456789abcdef0123456789abcdef"}}),
        ),
        usage: [("/a.arch".to_string(), Usage { input: 7, output: 3 })].into(),
    };
    persist::save(&path, &kept).expect("saved");
    let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(file["language"], "pt", "what is not ours stays");
    assert_eq!(file["assistant"]["provider"], "gemini");
    assert!(!file.to_string().contains(KEY), "the key is never in it as typed");
    assert_eq!(persist::load(&path), kept);

    let hostile = json!({"assistant": {
        "provider": "nobody", "model": "not a model!", "key_sealed": KEY,
        "usage": {"/a.arch": [7, 3], "/b.arch": "many", "/c.arch": [1], "/d.arch": [-1, 2]},
    }});
    std::fs::write(&path, hostile.to_string()).expect("a file");
    let read = persist::load(&path);
    assert_eq!(read.provider, Provider::Anthropic);
    assert_eq!(read.model, Provider::Anthropic.default_model());
    assert!(read.keys.get(read.provider).is_none(), "a plain key is no sealed key");
    assert_eq!(read.usage.keys().collect::<Vec<_>>(), ["/a.arch"]);
    std::fs::remove_file(&path).expect("a file to remove");
    assert_eq!(persist::load(&path), Stored::default(), "no file, the defaults");
    let _ = std::fs::remove_dir_all(&dir);
}
