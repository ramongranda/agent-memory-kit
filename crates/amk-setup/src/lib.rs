//! Validate and synchronize the curated skill packs across local client profiles.
pub mod suite;
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};
pub type Pack = BTreeMap<String, (PathBuf, String)>;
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
pub fn catalog(root: &Path, pack: &str) -> Result<Pack> {
    let suffixes = match pack {
        "amk" => "guide recall learn correction recipes handoff history maintenance onboarding",
        "skyvektor" => "guide inspect automate test verify recover teach compare diagnose",
        "amr" => "guide",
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
pub fn destinations() -> Result<BTreeMap<String, PathBuf>> {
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
pub fn sync(pack: &Pack, roots: &[PathBuf], action: &str) -> Result<usize> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_roundtrip_and_preflight_preserve_local_content() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let pack = catalog(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), "amk")?;
        for (name, (src, _)) in &pack {
            let dir = root.join("skills").join(name);
            fs::create_dir_all(dir.join("agents"))?;
            for f in FILES {
                fs::copy(src.join(f), dir.join(f))?;
            }
        }
        let roots: Vec<_> = (0..4)
            .map(|i| root.join(format!("client{i}/skills")))
            .collect();
        let source = || catalog(root, "amk");
        let run = |action| sync(&source()?, &roots, action);
        let foreign = roots[3].join("amk-recipes");
        fs::create_dir_all(&foreign)?;
        for action in ["install", "update", "remove"] {
            assert!(run(action).is_err());
            assert!(!roots[0].exists());
        }
        fs::remove_dir(&foreign)?;
        assert_eq!(run("install")?, 36);
        assert_eq!(run("install")?, 0);
        assert_eq!(run("check")?, 0);
        let file = root.join("skills/amk-guide/SKILL.md");
        let text = fs::read_to_string(&file)?;
        fs::write(&file, format!("{text}\nReviewed revision.\n"))?;
        assert!(run("check").is_err());
        assert_eq!(run("update")?, 4);
        assert_eq!(run("remove")?, 36);
        assert_eq!(run("remove")?, 0);
        run("install")?;
        let local = roots[3].join("amk-guide/SKILL.md");
        fs::write(&local, "custom")?;
        for action in ["check", "update", "remove"] {
            assert!(run(action).is_err());
            assert_eq!(fs::read_to_string(&local)?, "custom");
        }
        fs::write(&file, text.replace("name: amk-guide", "name: other"))?;
        assert!(source().is_err());
        Ok(())
    }
}
