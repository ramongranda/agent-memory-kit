//! Run each OpenCode call with disposable settings and only the lab MCP tools.
use super::{Env, Lab};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
};

fn answer(stream: &str) -> Result<String> {
    let mut text = String::new();
    for line in stream.lines().filter(|l| !l.trim().is_empty()) {
        let event: Value = serde_json::from_str(line).context("invalid OpenCode event")?;
        match event["type"].as_str() {
            Some("error") => bail!("OpenCode provider or session error"),
            Some("text") => text.push_str(event["part"]["text"].as_str().context("missing text")?),
            _ => {}
        }
    }
    ensure!(!text.trim().is_empty(), "empty OpenCode answer");
    Ok(text)
}

pub(super) async fn call(lab: &Lab, prompt: &str, server: &Value, env: &Env) -> Result<String> {
    let model = &env["AMK_EVAL_MODEL"];
    let (provider, id) = model.split_once('/').context("expected PROVIDER/MODEL")?;
    ensure!(
        !provider.is_empty() && !id.is_empty(),
        "expected PROVIDER/MODEL"
    );
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let home = temp.path();
    let data = home.join("data/opencode");
    fs::create_dir_all(&data)?;
    let auth: Value = serde_json::from_slice(&fs::read(&env["AMK_OPENCODE_AUTH"])?)?;
    ensure!(
        auth[provider]["type"] == "api",
        "dedicated OpenCode API profile required"
    );
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(data.join("auth.json"))?;
    serde_json::to_writer(file, &json!({(provider):auth[provider]}))?;
    let mut permission = json!({"*":"deny"});
    for tool in server["tools"].as_array().context("missing lab tools")? {
        let name = tool.as_str().context("invalid lab tool")?;
        ensure!(
            matches!(name, "amk_record" | "amk_brief"),
            "unknown lab tool"
        );
        permission[format!("lab_{name}")] = json!("allow");
    }
    let mut command = vec![server["command"].clone()];
    command.extend(
        server["args"]
            .as_array()
            .context("missing lab args")?
            .clone(),
    );
    let config = json!({"model":model, "small_model":model, "permission":permission,
        "mcp":{"lab":{"type":"local","command":command,"environment":server["env"],"timeout":30000}}});
    let settings = Env::from([
        ("HOME".into(), home.display().to_string()),
        (
            "XDG_DATA_HOME".into(),
            home.join("data").display().to_string(),
        ),
        ("OPENCODE_CONFIG_CONTENT".into(), config.to_string()),
        ("OPENCODE_DISABLE_AUTOUPDATE".into(), "true".into()),
    ]);
    let task = prompt.replace("agent-memory-kit amk_", "lab_amk_");
    let output = lab
        .run(
            "opencode",
            &[
                "run", "--pure", "--format", "json", "--title", "AMK lab", "--model", model, &task,
            ],
            &settings,
            None,
        )
        .await?;
    answer(&output)
}

#[test]
fn ignores_tool_echoes_and_rejects_failed_sessions() {
    let events = r#"{"type":"tool_use","part":{"text":"echo"}}
{"type":"text","part":{"text":"answer"}}"#;
    assert_eq!(answer(events).unwrap(), "answer");
    assert!(answer(&format!("{events}\n{}", json!({"type":"error"}))).is_err());
    assert!(answer("{}").is_err());
}
