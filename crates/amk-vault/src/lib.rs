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
pub mod linux;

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
    let id = Entry::new("default", "jenkins", "https://example.invalid", "alice").0;
    for other in [
        Entry::new("prod", "jenkins", "https://example.invalid", "alice"),
        Entry::new("default", "jira", "https://example.invalid", "alice"),
        Entry::new("default", "jenkins", "https://example.invalid/ci", "alice"),
        Entry::new("default", "jenkins", "https://example.invalid", "bob"),
    ] {
        assert_ne!(other.0, id);
    }
    assert!(validate("x\ny").is_err());
    assert!(validate("   ").is_err());
}

#[test]
#[ignore = "requires disposable desktop keyring"]
fn native_roundtrip() {
    let profile = format!("fixture-{}", std::process::id());
    let key = Entry::new(&profile, "test", "https://example.invalid", "test");
    assert!(key.load().unwrap().is_none());
    key.save("fixture-a").unwrap();
    // Exercise the original Linux attribute contract in the disposable D-Bus session.
    #[cfg(target_os = "linux")]
    {
        use secret_service::{blocking::SecretService, EncryptionType};
        let service = SecretService::connect(EncryptionType::Dh).unwrap();
        let store = service.get_default_collection().unwrap();
        let entries = store
            .search_items(std::collections::HashMap::from([
                ("application", "agent-memory-kit"),
                ("purpose", "vault-v1"),
                ("id", key.0.as_str()),
            ]))
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].get_secret().unwrap() == b"fixture-a");
        linux::with_keyring(|keyring| {
            assert!(keyring.hosted("unsupported").is_err());
            assert_eq!(keyring.hosted("openai")?.status()?, "missing");
            Ok(())
        })
        .unwrap();
    }
    assert!(key.save("invalid\nvalue").is_err());
    assert!(key.load().unwrap().unwrap().as_str() == "fixture-a");
    key.save("fixture-b").unwrap();
    assert!(key.load().unwrap().unwrap().as_str() == "fixture-b");
    key.remove().unwrap();
    key.remove().unwrap();
    assert!(key.load().unwrap().is_none());
}
