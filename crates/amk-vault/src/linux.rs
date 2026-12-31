//! Persistent Secret Service storage. Keep the original hosted-handoff namespace.
use crate::{validate, Action, Entry, Result, Secret};
use secret_service::{
    blocking::{Collection, Item, SecretService},
    EncryptionType,
};
use std::collections::HashMap;
use zeroize::Zeroizing;

const ERROR: &str = "persistent desktop keyring unavailable";
type Attributes<'a> = HashMap<&'a str, &'a str>;

pub struct Keyring<'a>(Collection<'a>);

/// Use the same unlocked, persistent collection throughout one broker operation.
pub fn with_keyring<T>(operation: impl FnOnce(&Keyring<'_>) -> Result<T>) -> Result<T> {
    let service = SecretService::connect(EncryptionType::Dh).map_err(|_| ERROR)?;
    let store = service.get_default_collection().map_err(|_| ERROR)?;
    if store.is_locked().map_err(|_| ERROR)? {
        return Err(ERROR);
    }
    match service.get_collection_by_alias("session") {
        Ok(session) if session.collection_path != store.collection_path => {}
        Err(secret_service::Error::NoResult) => {}
        _ => return Err(ERROR),
    }
    operation(&Keyring(store))
}

pub struct StoredEntry<'a> {
    store: &'a Collection<'a>,
    attributes: Attributes<'a>,
    label: String,
    item: Option<Item<'a>>,
}

impl<'a> Keyring<'a> {
    fn lookup(&'a self, attributes: Attributes<'a>, label: String) -> Result<StoredEntry<'a>> {
        let mut items = self.0.search_items(attributes.clone()).map_err(|_| ERROR)?;
        if items.len() > 1 {
            return Err("ambiguous credential");
        }
        Ok(StoredEntry {
            store: &self.0,
            attributes,
            label,
            item: items.pop(),
        })
    }

    /// Existing lab credentials are separate from profile-scoped service entries.
    pub fn hosted(&'a self, provider: &'a str) -> Result<StoredEntry<'a>> {
        if !matches!(provider, "openai" | "copilot") {
            return Err("unsupported lab provider");
        }
        self.lookup(
            HashMap::from([
                ("application", "agent-memory-kit"),
                ("purpose", "hosted-handoff"),
                ("provider", provider),
            ]),
            format!("Agent Memory Kit · {provider} lab"),
        )
    }
}

impl StoredEntry<'_> {
    pub fn status(&self) -> Result<&'static str> {
        match &self.item {
            None => Ok("missing"),
            Some(item) if item.is_locked().map_err(|_| ERROR)? => Ok("locked"),
            Some(_) => Ok("configured"),
        }
    }

    fn apply(self, action: Action) -> Result<Option<Secret>> {
        if self.status()? == "locked" {
            return Err(ERROR);
        }
        match (action, self.item) {
            (Action::Read, Some(item)) => {
                let bytes = Zeroizing::new(item.get_secret().map_err(|_| ERROR)?);
                let text = std::str::from_utf8(&bytes).map_err(|_| ERROR)?;
                validate(text)?;
                return Ok(Some(Zeroizing::new(text.to_owned())));
            }
            (Action::Write(value), _) => {
                self.store
                    .create_item(
                        &self.label,
                        self.attributes,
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

    pub fn load(self) -> Result<Option<Secret>> {
        self.apply(Action::Read)
    }
    pub fn save(self, value: &str) -> Result<()> {
        validate(value)?;
        self.apply(Action::Write(value)).map(drop)
    }
    pub fn remove(self) -> Result<()> {
        self.apply(Action::Delete).map(drop)
    }
}

impl Entry {
    pub(super) fn apply(&self, action: Action) -> Result<Option<Secret>> {
        with_keyring(|keyring| {
            keyring
                .lookup(
                    HashMap::from([
                        ("application", "agent-memory-kit"),
                        ("purpose", "vault-v1"),
                        ("id", self.0.as_str()),
                    ]),
                    format!("AMK · {}", &self.0[..12]),
                )?
                .apply(action)
        })
    }
}
