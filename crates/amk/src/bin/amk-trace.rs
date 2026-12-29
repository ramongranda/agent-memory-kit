//! Stdio forwarder used only inside disposable hosted-handoff profiles.
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, BufRead, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Child, Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Packet {
    method: Option<String>,
    params: Option<Params>,
}
#[derive(Deserialize)]
struct Params {
    name: Option<String>,
}

fn tool_name(line: &[u8]) -> Option<String> {
    let packet: Packet = serde_json::from_slice(line).ok()?;
    if packet.method.as_deref() != Some("tools/call") {
        return None;
    }
    let name = packet.params?.name?;
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
    {
        return None;
    }
    Some(name)
}
fn forward(child: &mut Child, folder: &Path) -> Result<()> {
    let mut pipe = child.stdin.take().context("missing launcher stdin")?;
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Some(name) = tool_name(&line) {
            let mut calls = OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(folder.join("calls"))?;
            writeln!(calls, "{name}")?;
        }
        pipe.write_all(&line)?;
        pipe.flush()?;
    }
    Ok(())
}
fn run() -> Result<ExitCode> {
    let binary = env::current_exe()?;
    let folder = binary.parent().context("missing trace directory")?;
    let launcher = fs::read_to_string(folder.join("launcher"))?;
    let mut child = Command::new(launcher)
        .args(env::args_os().skip(1))
        .stdin(Stdio::piped())
        .spawn()?;
    let forwarded = forward(&mut child, folder);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait()? {
            forwarded?;
            return Ok(ExitCode::from(status.code().unwrap_or(1) as u8));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            anyhow::bail!("launcher failed to close after EOF");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn main() -> Result<ExitCode> {
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_valid_tool_names_are_logged() {
        assert_eq!(tool_name(br#"{"method":"tools/call","params":{"name":"amk_brief","arguments":{"task":"example"}}}"#),Some("amk_brief".to_owned()));
        for line in [
            br#"{"method":"tools/list","params":{"name":"ignored"}}"#.as_slice(),
            br#"{"method":"tools/call","params":{"name":"line\nbreak"}}"#,
            br#"{"method":"tools/call","params":{"arguments":{"name":"nested"}}}"#,
            b"invalid",
        ] {
            assert!(tool_name(line).is_none());
        }
    }
}
