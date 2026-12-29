use crate::Pack;
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
pub type Cases = Vec<(String, String, String)>;
pub fn probes() -> Vec<(String, String, String, String)> {
    serde_json::from_str(include_str!("../../../eval/skill-probes.json")).unwrap()
}
pub fn cases(root: &Path, prefix: &str, pack: &Pack) -> Result<Cases> {
    let routes: indexmap::IndexMap<String, String> =
        serde_json::from_slice(&fs::read(root.join("eval/skill-routes.json"))?)?;
    let mut names: BTreeSet<_> = pack.keys().cloned().collect();
    names.insert("none".into());
    ensure!(
        names == routes.keys().cloned().collect()
            && routes.values().collect::<BTreeSet<_>>().len() == routes.len(),
        "invalid routing cases"
    );
    routes
        .into_iter()
        .enumerate()
        .map(|(i, (name, prompt))| {
            ensure!(
                !prompt.trim().is_empty()
                    && prompt.chars().count() <= 512
                    && !pack.keys().any(|n| prompt.to_lowercase().contains(n)),
                "invalid case prompt"
            );
            Ok((format!("{prefix}-{}", i + 1), prompt, name))
        })
        .collect()
}
pub fn digest(cases: &Cases) -> String {
    fingerprint(&json!([cases, probes()]))
}
pub fn fingerprint(value: &Value) -> String {
    // Historical fingerprints use default Python JSON formatting and escaped Unicode.
    fn encode(v: &Value) -> String {
        if let Some(a) = v.as_array() {
            return format!("[{}]", a.iter().map(encode).collect::<Vec<_>>().join(", "));
        }
        let mut out = String::new();
        for c in v.to_string().chars() {
            if (' '..='~').contains(&c) {
                out.push(c)
            } else {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out += &format!("\\u{unit:04x}");
                }
            }
        }
        out
    }
    format!("{:x}", Sha256::digest(encode(value).as_bytes()))
}
pub fn hashes(pack: &Pack) -> BTreeMap<&str, &str> {
    pack.iter()
        .map(|(n, (_, h))| (n.as_str(), h.as_str()))
        .collect()
}
