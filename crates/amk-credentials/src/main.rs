//! Run fixed lab operations using credentials stored in the user's Secret Service.
use amk_vault::linux::{with_keyring, Keyring};
use std::io::{self, IsTerminal, Write};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const PROVIDERS: [&str; 2] = ["openai", "copilot"];
const USAGE: &str = "amk credentials status | enroll <openai|copilot> | forget <openai|copilot> | run hosted-handoff";
type Result<T> = std::result::Result<T, &'static str>;

fn handoff(keyring: &Keyring) -> Result<()> {
    let credential = |provider| {
        keyring
            .hosted(provider)?
            .load()?
            .ok_or("credential missing; use enroll in a private terminal")
    };
    let openai = credential("openai")?;
    let copilot = credential("copilot")?;
    let script = std::env::current_exe()
        .map_err(|_| "installation unavailable")?
        .with_file_name("amk-handoff");
    if !script.is_file() {
        return Err("install the runtime before running the handoff");
    }
    let approved_path = std::fs::read_to_string(script.with_file_name("handoff-path"))
        .map_err(|_| "installed client paths unavailable")?;
    let mut child = Command::new(&script)
        .env_clear()
        .env("PATH", approved_path.trim())
        .env("LANG", "C.UTF-8")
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
    with_keyring(|keyring| {
        match command {
            "status" => {
                for provider in PROVIDERS {
                    let state = keyring.hosted(provider)?.status()?;
                    println!("{provider}: {state}");
                }
            }
            "run" => handoff(keyring)?,
            "enroll" => {
                if !io::stdin().is_terminal() {
                    return Err("enrollment requires a private interactive terminal");
                }
                let secret = Zeroizing::new(
                    rpassword::prompt_password(format!(
                        "Enter the {target} lab credential (hidden): "
                    ))
                    .map_err(|_| "private prompt unavailable")?,
                );
                if secret.trim().is_empty()
                    || secret.len() > 16 * 1024
                    || secret.chars().any(char::is_control)
                {
                    return Err("invalid credential");
                }
                keyring.hosted(target)?.save(&secret)?;
                println!("{target}: configured");
            }
            "forget" => {
                let entry = keyring.hosted(target)?;
                if entry.status()? != "missing" {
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
                    entry.remove()?;
                }
                println!("{target}: missing");
            }
            _ => return Err(USAGE),
        }
        Ok(())
    })
}

fn main() {
    if let Err(message) = execute(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
