//! Native persistent credentials for trusted AMK clients. Never expose this API over MCP.
use sha2::{Digest, Sha256};
use std::io::IsTerminal;
use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;
type Result<T> = std::result::Result<T, &'static str>;

pub struct Entry(String);

impl Entry {
    /// Each component is length-prefixed. Use a canonical, trusted endpoint including base path.
    pub fn new(profile: &str, service: &str, endpoint: &str, account: &str) -> Self {
        let mut hash = Sha256::new();
        for field in [profile, service, endpoint, account] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        Self(format!("{:x}", hash.finalize()))
    }
    pub fn prompt() -> Result<Secret> {
        if !std::io::stdin().is_terminal() {
            return Err("private terminal required");
        }
        let secret = Zeroizing::new(
            rpassword::prompt_password("API token (hidden): ")
                .map_err(|_| "terminal unavailable")?,
        );
        validate(&secret)?;
        Ok(secret)
    }
    pub fn load(&self) -> Result<Option<Secret>> {
        self.apply(Action::Read)
    }
    pub fn save(&self, value: &str) -> Result<()> {
        validate(value)?;
        self.apply(Action::Write(value)).map(drop)
    }
    pub fn remove(&self) -> Result<()> {
        self.apply(Action::Delete).map(drop)
    }
}

fn validate(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        Err("invalid credential")
    } else {
        Ok(())
    }
}

enum Action<'a> {
    Read,
    Write(&'a str),
    Delete,
}

#[cfg(target_os = "linux")]
impl Entry {
    fn apply(&self, action: Action) -> Result<Option<Secret>> {
        use secret_service::{blocking::SecretService, EncryptionType};
        const ERROR: &str = "persistent desktop keyring unavailable";
        let service = SecretService::connect(EncryptionType::Dh).map_err(|_| ERROR)?;
        let store = service.get_default_collection().map_err(|_| ERROR)?;
        if store.is_locked().map_err(|_| ERROR)?
            || service
                .get_collection_by_alias("session")
                .is_ok_and(|s| s.collection_path == store.collection_path)
        {
            return Err(ERROR);
        }
        let attributes = std::collections::HashMap::from([
            ("application", "agent-memory-kit"),
            ("purpose", "vault-v1"),
            ("id", self.0.as_str()),
        ]);
        let mut entries = store.search_items(attributes.clone()).map_err(|_| ERROR)?;
        if entries.len() > 1 {
            return Err("ambiguous credential");
        }
        let entry = entries.pop();
        if let Some(item) = &entry {
            if item.is_locked().map_err(|_| ERROR)? {
                return Err(ERROR);
            }
        }
        match (action, entry) {
            (Action::Read, Some(item)) => {
                let bytes = Zeroizing::new(item.get_secret().map_err(|_| ERROR)?);
                return Ok(Some(Zeroizing::new(
                    std::str::from_utf8(&bytes).map_err(|_| ERROR)?.to_owned(),
                )));
            }
            (Action::Write(value), _) => {
                store
                    .create_item(
                        &format!("AMK · {}", &self.0[..12]),
                        attributes,
                        value.as_bytes(),
                        true,
                        "text/plain",
                    )
                    .map_err(|_| ERROR)?;
            }
            (Action::Delete, Some(item)) => item.delete().map_err(|_| ERROR)?,
            _ => (),
        }
        Ok(None)
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl Entry {
    fn apply(&self, action: Action) -> Result<Option<Secret>> {
        const ERROR: &str = if cfg!(windows) {
            "Windows Credential Manager unavailable"
        } else {
            "macOS Keychain unavailable"
        };
        let entry = keyring::Entry::new("agent-memory-kit.vault-v1", &self.0).map_err(|_| ERROR)?;
        let result = match action {
            Action::Read => entry.get_password().map(|s| Some(Zeroizing::new(s))),
            Action::Delete => entry.delete_credential().map(|_| None),
            Action::Write(s) => return entry.set_password(s).map(|_| None).map_err(|_| ERROR),
        };
        match result {
            Err(keyring::Error::NoEntry) => Ok(None),
            other => other.map_err(|_| ERROR),
        }
    }
}

#[test]
fn separate_scopes() {
    assert_ne!(
        Entry::new("a", "bc", "d", "e").0,
        Entry::new("ab", "c", "d", "e").0
    );
    assert!(validate("x\ny").is_err());
}

#[test]
#[ignore = "requires disposable desktop keyring"]
fn native_roundtrip() {
    let key = Entry::new("fixture", "test", "https://example.invalid", "test");
    assert!(key.load().unwrap().is_none());
    key.save("fixture-a").unwrap();
    key.save("fixture-b").unwrap();
    assert!(key.load().unwrap().unwrap().as_str() == "fixture-b");
    key.remove().unwrap();
    assert!(key.load().unwrap().is_none());
}
