//! Exercise enrollment, rotation and forgetting in two private D-Bus sessions.
use anyhow::{ensure, Context, Result};
use std::{
    env, fs,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            fs::{DirBuilderExt, PermissionsExt},
            process::CommandExt,
        },
    },
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn interactive(
    broker: &Path,
    args: &[&str],
    prompt: &str,
    answer: &str,
    hidden: bool,
) -> Result<()> {
    let (mut master, mut slave) = (-1, -1);
    // openpty initializes both descriptors on success. Each File takes ownership once.
    ensure!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        } == 0
    );
    let mut master = unsafe { fs::File::from_raw_fd(master) };
    let slave = unsafe { fs::File::from_raw_fd(slave) };
    let mut cmd = Command::new(broker);
    cmd.args(args)
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    // After stdio setup, acquire the new session's controlling terminal.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = Daemon(cmd.spawn()?);
    drop(cmd);
    let until = Instant::now() + Duration::from_secs(15);
    let mut output = Vec::new();
    let mut sent = false;
    loop {
        ensure!(Instant::now() < until, "terminal prompt timed out");
        if !sent && String::from_utf8_lossy(&output).contains(prompt) {
            let mut attrs = std::mem::MaybeUninit::uninit();
            // tcgetattr initializes attrs only on successful return.
            ensure!(unsafe { libc::tcgetattr(master.as_raw_fd(), attrs.as_mut_ptr()) } == 0);
            if !hidden || unsafe { attrs.assume_init() }.c_lflag & libc::ECHO == 0 {
                writeln!(master, "{answer}")?;
                sent = true;
            }
        }
        let mut fd = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut fd, 1, 50) } > 0 {
            let mut buf = [0; 4096];
            match master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => output.extend_from_slice(&buf[..n]),
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) => return Err(e.into()),
            }
        }
    }
    ensure!(sent && child.0.wait()?.success());
    ensure!(
        !hidden || !String::from_utf8_lossy(&output).contains(answer),
        "terminal echoed fixture"
    );
    Ok(())
}
fn phase(base: &Path, phase: &str) -> Result<()> {
    let broker = base.join("amk-credentials");
    let mut daemon = Daemon(
        Command::new("gnome-keyring-daemon")
            .args(["--foreground", "--unlock", "--components=secrets"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    daemon
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(b"only-for-this-disposable-test")?;
    let status = || Command::new(&broker).arg("status").output();
    let start = Instant::now();
    let status_text = loop {
        let out = status()?;
        if out.status.success() {
            break String::from_utf8(out.stdout)?;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(6),
            "keyring unavailable"
        );
        thread::sleep(Duration::from_millis(100));
    };
    if phase == "enroll" {
        ensure!(status_text.contains("openai: missing"));
        for (provider, answer) in [
            ("openai", "oldopenai"),
            ("copilot", "currentcopilot"),
            ("openai", "currentopenai"),
        ] {
            interactive(&broker, &["enroll", provider], "(hidden):", answer, true)?;
        }
    } else {
        ensure!(
            phase == "restore"
                && status_text.lines().collect::<Vec<_>>()
                    == ["openai: configured", "copilot: configured"]
        );
        let invoke = |name: &str| Command::new(&broker).args(["run", name]).output();
        let out = invoke("hosted-handoff")?;
        ensure!(
            out.status.success()
                && String::from_utf8(out.stdout)?.trim() == "verified private pipe"
        );
        ensure!(!invoke("arbitrary")?.status.success());
        interactive(
            &broker,
            &["forget", "openai"],
            "credential:",
            "openai",
            false,
        )?;
        ensure!(
            String::from_utf8(status()?.stdout)?.contains("openai: missing")
                && !invoke("hosted-handoff")?.status.success()
        );
    }
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--credential-stdin"] {
        ensure!(
            serde_json::from_reader::<_, Vec<String>>(std::io::stdin().lock())?
                == ["currentopenai", "currentcopilot"]
        );
        ensure!(
            env::vars_os().all(|(_, v)| !["currentopenai", "currentcopilot"]
                .iter()
                .any(|token| v.to_string_lossy().contains(token)))
        );
        println!("verified private pipe");
        return Ok(());
    }
    if let [base, action] = args.as_slice() {
        return phase(Path::new(base), action);
    }
    ensure!(args.is_empty());
    let home = tempfile::tempdir()?;
    let base = home.path();
    let exe = env::current_exe()?;
    for (from, name) in [
        (
            exe.parent()
                .context("missing examples")?
                .parent()
                .context("missing debug")?
                .join("amk-credentials"),
            "amk-credentials",
        ),
        (exe.clone(), "amk-handoff"),
    ] {
        let dest = base.join(name);
        fs::copy(from, &dest)?;
        fs::set_permissions(dest, fs::Permissions::from_mode(0o700))?;
    }
    fs::write(base.join("handoff-path"), "/usr/bin:/bin")?;
    let run = base.join("run");
    fs::DirBuilder::new().mode(0o700).create(&run)?;
    for phase in ["enroll", "restore"] {
        ensure!(
            Command::new("timeout")
                .args(["90", "dbus-run-session", "--"])
                .arg(&exe)
                .arg(base)
                .arg(phase)
                .env_clear()
                .env("HOME", base)
                .env("PATH", "/usr/bin:/bin")
                .env("LANG", "C.UTF-8")
                .env("XDG_RUNTIME_DIR", &run)
                .env("XDG_CONFIG_HOME", base.join("config"))
                .env("XDG_DATA_HOME", base.join("data"))
                .status()?
                .success(),
            "phase {phase} failed"
        );
    }
    println!("PASS isolated keyring enrollment, rotation, restart, private pipe and forgetting");
    Ok(())
}
