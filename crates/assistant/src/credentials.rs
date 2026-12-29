//! Provider-scoped credentials shared by the two desktop UIs. Settings hold opaque
//! references or passphrase ciphertext. Never use a settings value as a service name.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use ring::rand::{SecureRandom, SystemRandom};
use serde_json::Value;

use crate::{Provider, key_ok, seal};

const UNAVAILABLE: &str = "Could not access the system credential store. Unlock it and try again.";
const MISSING: &str = "The saved key is missing. Enter it again or turn off Remember.";
const INVALID: &str = "Enter a valid API key.";

fn is_reference(text: &str) -> bool {
    text.strip_prefix("os1:").is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn reference() -> Result<String, &'static str> {
    let mut id = [0; 16];
    SystemRandom::new().fill(&mut id).map_err(|_| UNAVAILABLE)?;
    Ok(format!("os1:{:032x}", u128::from_be_bytes(id)))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records(BTreeMap<String, String>);

impl Records {
    pub fn from_settings(assistant: &Value) -> Self {
        let mut records = Self::default();
        for provider in Provider::ALL {
            if let Some(value) = assistant["keys"][provider.key()].as_str().filter(|v| is_reference(v) || seal::well_formed(v)) {
                records.0.insert(provider.key().into(), value.into());
            }
        }
        // Passphrase-protected keys remain portable. Never try the former embedded secret.
        if assistant.get("keys").is_none()
            && let Some(provider) = assistant["provider"].as_str().and_then(Provider::from_key)
            && let Some(value) = assistant["key_sealed"].as_str().filter(|v| seal::well_formed(v))
        {
            records.0.insert(provider.key().into(), value.into());
        }
        records
    }

    pub fn json(&self) -> Value {
        serde_json::json!(self.0)
    }

    pub fn get(&self, provider: Provider) -> Option<&str> {
        self.0.get(provider.key()).map(String::as_str)
    }

    pub fn protected(&self, provider: Provider) -> bool {
        self.get(provider).is_some_and(|v| !is_reference(v))
    }
}

enum Operation {
    Read,
    Write(String),
    Delete,
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn native(account: &str, operation: Operation) -> Result<Option<String>, &'static str> {
    use keyring::{Entry, Error};
    let entry = Entry::new("OpenArchiStudio.Assistant", account).map_err(|_| UNAVAILABLE)?;
    match operation {
        Operation::Read => match entry.get_password() {
            Ok(key) if key_ok(&key) => Ok(Some(key)),
            Ok(_) | Err(Error::NoEntry) => Err(MISSING),
            Err(_) => Err(UNAVAILABLE),
        },
        Operation::Write(key) => entry.set_password(&key).map(|()| None).map_err(|_| UNAVAILABLE),
        Operation::Delete => match entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(UNAVAILABLE),
        },
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn native(_: &str, _: Operation) -> Result<Option<String>, &'static str> {
    Err(UNAVAILABLE)
}

/// No Debug implementation: a successful read holds the plaintext.
enum Change {
    Loaded(String),
    Saved,
    Forgotten,
}

type Reply = Result<Change, &'static str>;
type Backend = fn(&str, Operation) -> Result<Option<String>, &'static str>;

struct Pending {
    provider: Provider,
    replacement: Option<String>,
    result: Receiver<Reply>,
}

#[derive(Default)]
pub struct Vault {
    pub records: Records,
    pub remember: bool,
    pub protect: bool,
    pub key_saved: bool,
    pub problem: Option<String>,
    pending: Option<Pending>,
    #[cfg(any(test, feature = "testing"))]
    memory: bool,
}

impl Vault {
    /// UI tests opt into an isolated store. Production always uses the native backend.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_tests() -> Self {
        Self { memory: true, ..Self::default() }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Clear the previous provider's state before loading this one. An environment
    /// override does not need to unlock the OS store and is never copied into it.
    pub fn select(&mut self, provider: Provider, has_override: bool) {
        self.remember = self.records.get(provider).is_some();
        self.protect = self.records.protected(provider);
        self.key_saved = false;
        self.problem = None;
        if !has_override {
            self.load(provider);
        }
    }

    pub fn edited(&mut self) {
        self.key_saved = false;
        self.problem = None;
    }

    pub fn set_remember(&mut self, provider: Provider, on: bool) {
        self.edited();
        self.remember = on;
        if !on {
            self.protect = false;
            self.replace(provider, None);
        }
    }

    pub fn store(&mut self, provider: Provider, key: &str, passphrase: &str) {
        if self.busy() || !self.remember {
            return;
        }
        self.edited();
        if self.protect {
            match seal::seal_passphrase(passphrase, key) {
                Ok(sealed) => {
                    self.replace(provider, Some(sealed));
                    self.key_saved = !self.busy();
                }
                Err(error) => self.problem = Some(error),
            }
        } else if let Err(error) = self.save(provider, key) {
            self.problem = Some(error.into());
        }
    }

    pub fn unlock(&mut self, provider: Provider, passphrase: &str) -> Option<String> {
        let sealed = self.records.get(provider)?;
        match seal::open_passphrase(passphrase, sealed) {
            Ok(key) => {
                self.key_saved = true;
                self.problem = None;
                Some(key)
            }
            Err(error) => {
                self.problem = Some(error);
                None
            }
        }
    }

    fn load(&mut self, provider: Provider) {
        if let Some(id) = self.records.get(provider).filter(|id| is_reference(id)) {
            self.start(provider, id.to_owned(), Operation::Read, None);
        }
    }

    fn save(&mut self, provider: Provider, key: &str) -> Result<(), &'static str> {
        let key = key.trim();
        if !key_ok(key) {
            return Err(INVALID);
        }
        let id = match self.records.get(provider).filter(|id| is_reference(id)) {
            Some(id) => id.to_owned(),
            None => reference()?,
        };
        self.start(provider, id.clone(), Operation::Write(key.into()), Some(id));
        Ok(())
    }

    /// Remove any OS copy before switching to passphrase-only protection or forgetting.
    /// A failed deletion leaves the old reference intact so the user can retry.
    fn replace(&mut self, provider: Provider, sealed: Option<String>) {
        if let Some(id) = self.records.get(provider).filter(|id| is_reference(id)) {
            self.start(provider, id.to_owned(), Operation::Delete, sealed);
        } else {
            self.commit(provider, sealed);
        }
    }

    fn commit(&mut self, provider: Provider, replacement: Option<String>) {
        if let Some(value) = replacement {
            self.records.0.insert(provider.key().into(), value);
        } else {
            self.records.0.remove(provider.key());
        }
    }

    fn start(&mut self, provider: Provider, id: String, operation: Operation, replacement: Option<String>) {
        if self.busy() {
            return;
        }
        let account = format!("{}-{id}", provider.key());
        let saving = replacement.is_some();
        let (tx, result) = mpsc::channel();
        self.pending = Some(Pending { provider, replacement, result });
        let run = move |backend: Backend| {
            let reply = backend(&account, operation).map(|key| match key {
                Some(key) => Change::Loaded(key),
                None if saving => Change::Saved,
                None => Change::Forgotten,
            });
            let _ = tx.send(reply);
        };
        #[cfg(any(test, feature = "testing"))]
        if self.memory {
            run(memory);
            return;
        }
        // A locked keychain can prompt or wait for D-Bus. Keep that off the UI thread.
        let _ = std::thread::Builder::new().name("credential-store".into()).spawn(move || run(native));
    }

    /// A failed operation never discards the saved record. Only a read returns plaintext.
    pub fn finish(&mut self) -> Option<String> {
        match self.poll()? {
            Ok(Change::Loaded(key)) => {
                self.key_saved = true;
                Some(key)
            }
            Ok(Change::Saved) => {
                self.key_saved = true;
                None
            }
            Ok(Change::Forgotten) => None,
            Err(error) => {
                self.remember = true;
                self.problem = Some(error.into());
                None
            }
        }
    }

    fn poll(&mut self) -> Option<Reply> {
        let pending = self.pending.as_ref()?;
        let reply = match pending.result.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Disconnected) => Err(UNAVAILABLE),
            Err(TryRecvError::Empty) => return None,
        };
        let pending = self.pending.take()?;
        if matches!(reply, Ok(Change::Saved | Change::Forgotten)) {
            self.commit(pending.provider, pending.replacement);
        }
        Some(reply)
    }
}

#[cfg(any(test, feature = "testing"))]
fn memory(account: &str, operation: Operation) -> Result<Option<String>, &'static str> {
    thread_local! {
        static KEYS: std::cell::RefCell<BTreeMap<String, String>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    }
    KEYS.with_borrow_mut(|keys| match operation {
        Operation::Read => keys.get(account).cloned().map(Some).ok_or(MISSING),
        Operation::Write(key) => {
            keys.insert(account.into(), key);
            Ok(None)
        }
        Operation::Delete => {
            keys.remove(account);
            Ok(None)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_are_scoped_to_the_provider_and_removed_on_forget() {
        let mut vault = Vault::for_tests();
        let p = Provider::Anthropic;
        assert!(vault.save(p, "short").is_err());
        assert!(!vault.busy());
        assert!(vault.save(p, "test-credential").is_ok());
        assert!(matches!(vault.poll(), Some(Ok(Change::Saved))));
        let records = vault.records.json();
        assert!(!records.to_string().contains("test-credential"));
        let mut other = Vault::for_tests();
        other.records = Records::from_settings(&json!({"keys": {"openai": records[p.key()]}}));
        other.load(Provider::OpenAi);
        assert!(matches!(other.poll(), Some(Err(MISSING))));
        other.records = Records::from_settings(&json!({"keys": records}));
        other.load(p);
        assert!(matches!(other.poll(), Some(Ok(Change::Loaded(k))) if k == "test-credential"));
        vault.replace(p, None);
        assert!(matches!(vault.poll(), Some(Ok(Change::Forgotten))));
        other.load(p);
        assert!(matches!(other.poll(), Some(Err(MISSING))));
        assert!(other.records.get(p).is_some());
    }

    #[test]
    fn switching_to_a_passphrase_removes_the_os_copy() {
        let p = Provider::Anthropic;
        let mut vault = Vault::for_tests();
        vault.set_remember(p, true);
        vault.store(p, "test-credential", "");
        vault.finish();
        let mut previous = Vault::for_tests();
        previous.records = vault.records.clone();
        vault.protect = true;
        vault.store(p, "test-credential", "test passphrase");
        vault.finish();
        assert!(vault.records.protected(p));
        previous.load(p);
        assert!(matches!(previous.poll(), Some(Err(MISSING))));
        assert!(vault.unlock(p, "test passphrase").is_some_and(|k| k == "test-credential"));
    }

    #[test]
    #[ignore = "requires an unlocked desktop credential store"]
    fn native_store_round_trip() -> Result<(), &'static str> {
        let account = format!("test-{}", reference()?);
        native(&account, Operation::Write("test-credential".into()))?;
        let read = native(&account, Operation::Read);
        native(&account, Operation::Delete)?;
        assert!(read?.is_some_and(|k| k == "test-credential"));
        assert!(matches!(native(&account, Operation::Read), Err(MISSING)));
        Ok(())
    }

    #[test]
    fn failed_removal_keeps_the_reference_and_does_not_expose_the_key() {
        let mut vault = Vault::for_tests();
        let p = Provider::Anthropic;
        assert!(vault.save(p, "test-credential").is_ok());
        assert!(matches!(vault.poll(), Some(Ok(Change::Saved))));
        let old = vault.records.clone();
        let (tx, result) = mpsc::channel();
        vault.pending = Some(Pending { provider: p, replacement: None, result });
        drop(tx);
        assert!(matches!(vault.poll(), Some(Err(UNAVAILABLE))));
        assert_eq!(vault.records, old);
    }
}
