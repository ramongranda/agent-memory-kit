use amk_setup::{catalog, destinations, sync, Pack};
use anyhow::{ensure, Context, Result};
use clap::Parser;
use serde_json::{json, Value};
use std::{
    io,
    path::{Path, PathBuf},
};
#[derive(Parser)]
struct Args {
    action: String,
    #[arg(long)]
    root: Option<PathBuf>,
    #[arg(long)]
    skyvektor: Option<PathBuf>,
    #[arg(long)]
    router: Option<PathBuf>,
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
            if let Some(router) = args.router {
                pack.extend(catalog(&router, "amr")?)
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
