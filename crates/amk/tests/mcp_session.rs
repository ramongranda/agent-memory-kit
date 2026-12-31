use anyhow::Result;
use rmcp::{model::CallToolRequestParams, transport::TokioChildProcess, ServiceExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
use tokio::process::Command;

#[tokio::test]
async fn validation_errors_keep_the_backend_but_rebinding_replaces_it() -> Result<()> {
    tokio::time::timeout(Duration::from_secs(15), session_sequence()).await?
}

async fn session_sequence() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .arg(repo)
        .status()
        .await?
        .success());
    let backend = repo.join("basic-memory");
    let starts = repo.join("starts");
    let tools: Vec<_> = [
        "bm_search",
        "bm_context",
        "bm_read",
        "bm_write",
        "bm_edit",
        "bm_delete",
    ]
    .map(|name| json!({"name":name,"inputSchema":{"type":"object"}}))
    .into();
    // Only the handshake and tool catalog are needed for these local validations.
    fs::write(
        &backend,
        r#"#!/bin/sh
if [ "$1" = project ]; then echo "$LISTING"; exit 0; fi
echo "$$" >> "$STARTS"
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
    case "$line" in
      *'"method":"initialize"'*) result='{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}' ;;
      *'"method":"tools/list"'*) result="$CATALOG" ;;
      *'"method":"tools/call"'*) exit 1 ;;
      *) continue ;;
    esac
    printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"#,
    )?;
    fs::set_permissions(&backend, fs::Permissions::from_mode(0o700))?;
    let app = env!("CARGO_BIN_EXE_amk");
    let command = || {
        let mut cmd = Command::new(app);
        cmd.arg("--repo")
            .arg(repo)
            .env("XDG_CONFIG_HOME", repo.join("config"))
            .env("AMK_RESOLVER", app)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env(
                "LISTING",
                json!({"projects":[{"name":"global","local_path":repo}]}).to_string(),
            )
            .env("CATALOG", json!({"tools":tools}).to_string())
            .env("STARTS", &starts);
        cmd
    };
    let bound = command().arg("bind").output().await?;
    assert!(bound.status.success(), "{:?}", bound.stderr);
    let binding: Value = serde_json::from_slice(&bound.stdout)?;
    let path = binding["profile"].as_str().unwrap();
    let mut profile: Value = serde_json::from_slice(&fs::read(path)?)?;
    let mut server = command();
    server.arg("mcp");
    let client = ().serve(TokioChildProcess::new(server)?).await?;
    let invalid = CallToolRequestParams::new("amk_compare").with_arguments(
        json!({"key":"invalid key","revisions":[],"checksum":"test"})
            .as_object()
            .unwrap()
            .clone(),
    );
    let valid = CallToolRequestParams::new("amk_read_passage").with_arguments(
        json!({"ref":"missing","checksum":"test"})
            .as_object()
            .unwrap()
            .clone(),
    );
    assert_eq!(client.call_tool(invalid).await?.is_error, Some(true));
    assert_eq!(
        client.call_tool(valid.clone()).await?.structured_content,
        Some(json!({"status":"empty"}))
    );
    assert_eq!(fs::read_to_string(&starts)?.lines().count(), 1);
    profile["scope"] = json!(uuid::Uuid::new_v4());
    fs::write(path, serde_json::to_vec(&profile)?)?;
    assert_eq!(
        client.call_tool(valid.clone()).await?.structured_content,
        Some(json!({"status":"empty"}))
    );
    assert_eq!(fs::read_to_string(&starts)?.lines().count(), 2);
    // A real transport failure must invalidate the client, without replaying the failed call.
    let note = format!("Projects/{}/note.md", profile["scope"].as_str().unwrap());
    fs::create_dir_all(repo.join(&note).parent().unwrap())?;
    fs::write(repo.join(&note), "fixture")?;
    let reference = format!(
        "note-{:.20}",
        format!("{:x}", Sha256::digest(note.as_bytes()))
    );
    let read = CallToolRequestParams::new("amk_read_passage").with_arguments(
        json!({"ref":reference,"checksum":"test"})
            .as_object()
            .unwrap()
            .clone(),
    );
    assert_eq!(client.call_tool(read).await?.is_error, Some(true));
    assert_eq!(fs::read_to_string(&starts)?.lines().count(), 2);
    assert_eq!(
        client.call_tool(valid.clone()).await?.structured_content,
        Some(json!({"status":"empty"}))
    );
    assert_eq!(fs::read_to_string(&starts)?.lines().count(), 3);
    fs::remove_file(path)?;
    assert_eq!(client.call_tool(valid).await?.is_error, Some(true));
    client.cancel().await?;
    Ok(())
}
