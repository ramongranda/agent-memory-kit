//! Run fixed lab operations using credentials stored in the user's Secret Service.
use secret_service::blocking::{Collection, Item, SecretService};
use secret_service::EncryptionType;
use std::collections::HashMap;
use std::io::{self, IsTerminal, Write};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const PROVIDERS: [&str; 2] = ["openai", "copilot"];
const USAGE: &str = "amk credentials status | enroll <openai|copilot> | forget <openai|copilot> | run hosted-handoff";
type Result<T> = std::result::Result<T, &'static str>;

fn attributes(provider: &str) -> HashMap<&str, &str> {
    HashMap::from([
        ("application", "agent-memory-kit"),
        ("purpose", "hosted-handoff"),
        ("provider", provider),
    ])
}

fn item<'a>(collection: &'a Collection<'a>, provider: &str) -> Result<Option<Item<'a>>> {
    let mut items = collection
        .search_items(attributes(provider))
        .map_err(|_| "keyring search failed")?;
    if items.len() > 1 {
        return Err("duplicate credential entries; inspect the desktop keyring");
    }
    Ok(items.pop())
}

fn credential(collection: &Collection, provider: &str) -> Result<Zeroizing<String>> {
    let entry = item(collection, provider)?
        .ok_or("credential missing; use enroll in a private terminal")?;
    if entry.is_locked().map_err(|_| "keyring unavailable")? {
        return Err("unlock your desktop keyring");
    }
    let bytes = entry.get_secret().map_err(|_| "credential unavailable")?;
    String::from_utf8(bytes)
        .map(Zeroizing::new)
        .map_err(|_| "credential is not text")
}

fn handoff(collection: &Collection) -> Result<()> {
    let openai = credential(collection, "openai")?;
    let copilot = credential(collection, "copilot")?;
    let script = std::env::current_exe()
        .map_err(|_| "installation unavailable")?
        .with_file_name("hosted-handoff.py");
    if !script.is_file() {
        return Err("install the runtime before running the handoff");
    }
    let approved_path = std::fs::read_to_string(script.with_file_name("handoff-path"))
        .map_err(|_| "installed client paths unavailable")?;
    let mut child = Command::new("/usr/bin/python3")
        .env_clear()
        .env("PATH", approved_path.trim())
        .env("LANG", "C.UTF-8")
        .arg("-I")
        .arg(script)
        .arg("--credential-stdin")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| "could not start the installed handoff")?;
    let sent = match child.stdin.take() {
        Some(pipe) => serde_json::to_writer(pipe, &[openai.as_str(), copilot.as_str()]).is_ok(),
        None => false,
    };
    drop(openai);
    drop(copilot);
    let status = child.wait().map_err(|_| "could not wait for the handoff")?;
    if !sent || !status.success() {
        return Err("hosted handoff failed");
    }
    Ok(())
}

fn execute(args: &[String]) -> Result<()> {
    let command = args.first().map(String::as_str).unwrap_or("");
    let target = args.get(1).map(String::as_str).unwrap_or("");
    if !matches!(
        (command, args.len()),
        ("status", 1) | ("run" | "enroll" | "forget", 2)
    ) || (command == "run" && target != "hosted-handoff")
        || (matches!(command, "enroll" | "forget") && !PROVIDERS.contains(&target))
    {
        return Err(USAGE);
    }
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|_| "desktop Secret Service unavailable")?;
    let collection = service
        .get_default_collection()
        .map_err(|_| "persistent default keyring unavailable")?;
    if let Ok(session) = service.get_collection_by_alias("session") {
        if session.collection_path == collection.collection_path {
            return Err("select a persistent desktop keyring as the default collection");
        }
    }
    if collection.is_locked().map_err(|_| "keyring unavailable")? {
        return Err("unlock the default desktop keyring");
    }
    match command {
        "status" => {
            for provider in PROVIDERS {
                let state = match item(&collection, provider)? {
                    None => "missing",
                    Some(entry) if entry.is_locked().map_err(|_| "keyring unavailable")? => {
                        "locked"
                    }
                    Some(_) => "configured",
                };
                println!("{provider}: {state}");
            }
        }
        "run" => handoff(&collection)?,
        "enroll" => {
            if !io::stdin().is_terminal() {
                return Err("enrollment requires a private interactive terminal");
            }
            let secret = Zeroizing::new(
                rpassword::prompt_password(format!("Enter the {target} lab credential (hidden): "))
                    .map_err(|_| "private prompt unavailable")?,
            );
            if secret.trim().is_empty()
                || secret.len() > 16 * 1024
                || secret.chars().any(char::is_control)
            {
                return Err("invalid credential");
            }
            collection
                .create_item(
                    &format!("Agent Memory Kit · {target} lab"),
                    attributes(target),
                    secret.as_bytes(),
                    true,
                    "text/plain",
                )
                .map_err(|_| "could not store credential")?;
            println!("{target}: configured");
        }
        "forget" => {
            if let Some(entry) = item(&collection, target)? {
                if !io::stdin().is_terminal() {
                    return Err("removal requires an interactive terminal");
                }
                print!("Type {target} to remove this lab credential: ");
                io::stdout().flush().map_err(|_| "terminal unavailable")?;
                let mut answer = String::new();
                io::stdin()
                    .read_line(&mut answer)
                    .map_err(|_| "terminal unavailable")?;
                if answer.trim() != target {
                    return Err("cancelled");
                }
                entry.delete().map_err(|_| "could not remove credential")?;
            }
            println!("{target}: missing");
        }
        _ => return Err(USAGE),
    }
    Ok(())
}

fn main() {
    if let Err(message) = execute(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
