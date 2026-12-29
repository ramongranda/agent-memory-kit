//! Validate and synchronize the curated skill packs across local client profiles.
use anyhow::{bail, ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};
type Pack = BTreeMap<String, (PathBuf, String)>;
const MARKER: &str = ".amk-skills-v1";
const FILES: [&str; 2] = ["SKILL.md", "agents/openai.yaml"];
fn entries(dir: &Path) -> Result<BTreeSet<String>> {
    ensure!(dir.is_dir() && !dir.is_symlink(), "expected real directory");
    fs::read_dir(dir)?
        .map(|e| {
            e?.file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid filename"))
        })
        .collect()
}
fn digest(dir: &Path, installed: bool) -> Result<String> {
    let mut expected = BTreeSet::from(["SKILL.md".to_string(), "agents".to_string()]);
    if installed {
        expected.insert(MARKER.into());
    }
    ensure!(
        entries(dir)? == expected
            && entries(&dir.join("agents"))? == ["openai.yaml".to_string()].into(),
        "unexpected skill contents"
    );
    let mut hash = Sha256::new();
    for name in FILES {
        let p = dir.join(name);
        ensure!(p.is_file() && !p.is_symlink(), "unsafe skill file");
        hash.update(Sha256::digest(fs::read(p)?));
    }
    if installed {
        let p = dir.join(MARKER);
        ensure!(p.is_file() && !p.is_symlink(), "unsafe ownership marker")
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn catalog(root: &Path, pack: &str) -> Result<Pack> {
    let suffixes = match pack {
        "amk" => "guide recall learn correction recipes handoff history maintenance onboarding",
        "skyvektor" => "guide inspect automate test verify recover teach compare diagnose",
        _ => bail!("unknown pack"),
    };
    let names: BTreeSet<_> = suffixes
        .split_whitespace()
        .map(|n| format!("{pack}-{n}"))
        .collect();
    let base = root.join("skills");
    ensure!(entries(&base)? == names, "unexpected skill set");
    let mut out = Pack::new();
    for name in names {
        let folder = base.join(&name);
        let hash = digest(&folder, false)?;
        let body = fs::read_to_string(folder.join("SKILL.md"))?;
        let lines: Vec<_> = body.lines().collect();
        ensure!(
            lines.len() >= 7
                && lines[0] == "---"
                && lines[1] == format!("name: {name}")
                && lines[3] == "---"
                && lines[5].starts_with("# "),
            "invalid skill frontmatter"
        );
        let desc = lines[2]
            .strip_prefix("description: ")
            .context("missing description")?;
        let _: String = serde_json::from_str(desc)?;
        ensure!(
            (40..=1039).contains(&lines[2].chars().count())
                && fs::read_to_string(folder.join(FILES[1]))?.contains(&format!("Use ${name} ")),
            "invalid skill description or invocation"
        );
        out.insert(name, (folder, hash));
    }
    Ok(out)
}
fn destinations() -> Result<BTreeMap<String, PathBuf>> {
    let home = PathBuf::from(env::var_os("HOME").context("missing home")?);
    Ok([
        ("codex", "CODEX_HOME", ".codex", "skills"),
        ("copilot", "COPILOT_HOME", ".copilot", "skills"),
        ("claude", "CLAUDE_CONFIG_DIR", ".claude", "skills"),
        ("opencode", "XDG_CONFIG_HOME", ".config", "opencode/skills"),
    ]
    .into_iter()
    .map(|(name, var, default, sub)| {
        (
            name.into(),
            env::var_os(var)
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(default))
                .join(sub),
        )
    })
    .collect())
}
fn verify(dir: &Path, name: &str) -> Result<String> {
    let hash = digest(dir, true)?;
    ensure!(
        fs::read_to_string(dir.join(MARKER))? == format!("{name} {hash}"),
        "unmanaged or locally edited skill"
    );
    Ok(hash)
}
fn sync(pack: &Pack, roots: &[PathBuf], action: &str) -> Result<usize> {
    ensure!(
        matches!(action, "install" | "update" | "check" | "remove"),
        "invalid action"
    );
    let mut changes = vec![];
    for root in roots.iter().collect::<BTreeSet<_>>() {
        ensure!(
            root.is_absolute() && !root.is_symlink(),
            "unsafe destination"
        );
        for (name, (src, hash)) in pack {
            ensure!(
                Path::new(name).components().count() == 1
                    && !name.starts_with('.')
                    && !name.contains('/'),
                "invalid skill name"
            );
            let dest = root.join(name);
            ensure!(!dest.is_symlink(), "refusing linked destination");
            let exists = dest.exists();
            if exists {
                let current = verify(&dest, name)?;
                if action != "remove" && &current == hash {
                    continue;
                }
                ensure!(action != "install", "use update for existing skill");
            } else if action == "remove" {
                continue;
            }
            ensure!(action != "check", "missing or outdated skill");
            changes.push((name, src, hash, dest, exists));
        }
    }
    let count = changes.len();
    for (name, src, hash, dest, exists) in changes {
        let parent = dest.parent().unwrap();
        fs::create_dir_all(parent)?;
        let tmp = tempfile::tempdir_in(parent)?;
        let new = tmp.path().join("new");
        let old = tmp.path().join("old");
        if action != "remove" {
            ensure!(digest(src, false)? == *hash, "skill source changed");
            fs::create_dir_all(new.join("agents"))?;
            for f in FILES {
                fs::copy(src.join(f), new.join(f))?;
            }
            ensure!(digest(&new, false)? == *hash, "skill source changed");
            fs::write(new.join(MARKER), format!("{name} {hash}"))?;
        }
        if exists {
            fs::rename(&dest, &old)?;
        }
        let commit: Result<()> = (|| {
            if exists {
                verify(&old, name)?;
            }
            if action != "remove" {
                fs::rename(&new, &dest)?;
            }
            Ok(())
        })();
        if let Err(e) = commit {
            if exists && fs::rename(&old, &dest).is_err() {
                let saved = tmp.keep();
                bail!(
                    "could not restore skill; preserved original in {}",
                    saved.display()
                )
            }
            return Err(e);
        }
    }
    Ok(count)
}
#[derive(Parser)]
struct Args {
    action: String,
    #[arg(long)]
    root: Option<PathBuf>,
    #[arg(long)]
    skyvektor: Option<PathBuf>,
    #[arg(long)]
    client: Vec<String>,
}
fn run() -> Result<Value> {
    let args = Args::parse();
    let root = args
        .root
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    match args.action.as_str() {
        "catalog" => {
            let data: Value = serde_json::from_reader(io::stdin().lock())?;
            Ok(json!(catalog(
                Path::new(data["root"].as_str().context("missing root")?),
                data["prefix"].as_str().context("missing prefix")?
            )?))
        }
        "destinations" => Ok(json!(destinations()?)),
        "sync" => {
            let (pack, roots, action): (Pack, Vec<PathBuf>, String) =
                serde_json::from_reader(io::stdin().lock())?;
            Ok(json!(sync(&pack, &roots, &action)?))
        }
        action => {
            let mut pack = catalog(&root, "amk")?;
            if let Some(sky) = args.skyvektor {
                pack.extend(catalog(&sky, "skyvektor")?)
            }
            let changed = if action == "validate" {
                0
            } else {
                ensure!(!args.client.is_empty(), "choose at least one client");
                let clients = destinations()?;
                let roots = args
                    .client
                    .iter()
                    .map(|name| clients.get(name).cloned().context("unknown client"))
                    .collect::<Result<Vec<_>>>()?;
                sync(&pack, &roots, action)?
            };
            Ok(json!({"action":action,"skills":pack.len(),"changed":changed}))
        }
    }
}
fn main() -> Result<()> {
    println!("{}", run()?);
    Ok(())
}
