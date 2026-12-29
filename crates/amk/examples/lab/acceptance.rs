use super::*;
use rmcp::{
    model::CallToolRequestParams,
    service::{RoleClient, RunningService},
    transport::TokioChildProcess,
    ServiceExt,
};

pub struct Client(RunningService<RoleClient, ()>);
impl Client {
    pub async fn start(command: Command) -> Result<Self> {
        let session = ().serve(TokioChildProcess::new(command)?).await?;
        Ok(Self(session))
    }
    pub async fn call(&self, name: &str, args: Value) -> Result<Value> {
        let r = self
            .0
            .call_tool(
                CallToolRequestParams::new(name.to_owned())
                    .with_arguments(args.as_object().context("expected object")?.clone()),
            )
            .await?;
        ensure!(
            r.is_error != Some(true),
            "tool error {name}: {:?}",
            r.content
        );
        let text = r
            .content
            .first()
            .and_then(|c| c.as_text())
            .context("missing text")?;
        Ok(serde_json::from_str(&text.text)?)
    }
}
pub async fn patterns(lab: &Fixture) -> Result<()> {
    lab.amk(&["bind", "--project", "atlas-lab"], Value::Null)
        .await?;
    let anchor = lab.repo.join("fixture.txt");
    fs::write(&anchor, "original")?;
    lab.run("amk", &["mcp"], None, None).await?;
    let mut command = lab.command("amk")?;
    command.arg("mcp");
    let client = Client::start(command).await?;
    let observation = |i: u32| json!({"key":format!("sample.{i}"),"text":"private-marker","reason":"synthetic test","source":format!("independent:{i}"),"op":uuid::Uuid::new_v4(),"files":["fixture.txt"],"kind":"observation","workflow":{"context":"translation","steps":["inspect","transform","verify"],"outcome":"verified"}});
    let candidates = || client.call("amk_patterns", json!({}));
    let mut one = observation(1);
    ensure!(client.call("amk_record", one.clone()).await?["status"] == "created");
    ensure!(client.call("amk_record", one.clone()).await?["status"] == "unchanged");
    one["workflow"]["outcome"] = json!("failed");
    ensure!(client.call("amk_record", one).await?["status"] == "conflict");
    client.call("amk_record", observation(2)).await?;
    ensure!(candidates().await?["candidates"] == json!([]));
    let proposal = &client.call("amk_record", observation(3)).await?["skill_proposal"];
    let expected = json!([proposal]);
    ensure!(proposal["support"] == 3 && candidates().await?["candidates"] == expected);
    ensure!(!proposal.to_string().contains("private-marker"));
    let pin = proposal["pin"].as_str().context("missing pin")?;
    ensure!(lab.amk(&["patterns"], json!({})).await?["candidates"] == expected);
    let args = ["draft-skill", pin];
    let draft = lab.amk(&args, json!({})).await?;
    let path = Path::new(draft["path"].as_str().context("missing path")?);
    ensure!(path.starts_with(lab.home.path()) && !path.starts_with(&lab.repo));
    let body = fs::read_to_string(path)?;
    ensure!(!body.contains("private-marker") && body.contains("transform"));
    ensure!(lab.amk(&args, json!({})).await? == draft);
    fs::write(path, "human edit")?;
    ensure!(
        lab.amk(&args, json!({})).await?["status"] == "conflict"
            && fs::read_to_string(path)? == "human edit"
    );
    let mut dup = observation(9);
    dup["source"] = json!(" INDEPENDENT:1 ");
    ensure!(client
        .call("amk_record", dup)
        .await?
        .get("skill_proposal")
        .is_none());
    ensure!(candidates().await?["candidates"] == expected);
    fs::write(&anchor, "changed")?;
    ensure!(candidates().await?["candidates"] == json!([]));
    ensure!(lab.amk(&args, json!({})).await?["status"] == "stale");
    fs::write(anchor, "original")?;
    ensure!(candidates().await?["candidates"] == expected);
    let mut failed = observation(4);
    failed["workflow"]["outcome"] = json!("failed");
    client.call("amk_record", failed).await?;
    ensure!(candidates().await?["candidates"] == json!([]));
    client.0.cancel().await?;
    Ok(())
}
pub async fn publication(lab: &mut Fixture) -> Result<()> {
    let path = "Global/Reviewed/compiler-guide.md";
    let repos = [lab.repo.clone(), lab.home.path().join("second")];
    fs::create_dir(&repos[1])?;
    for (i, repo) in repos.iter().enumerate() {
        lab.repo = repo.clone();
        lab.run("git", &["init", "-q"], None, None).await?;
        lab.amk(
            &["bind", "--project", "atlas-lab", "--share", path],
            Value::Null,
        )
        .await?;
        ensure!(lab.amk(&["record"],json!({"key":format!("private-{i}"),"text":"Fixture detail","reason":"Validated test","source":format!("private-result-{i}"),"op":uuid::Uuid::new_v4()})).await?["status"]=="created");
    }
    lab.repo = repos[0].clone();
    let staged=lab.amk(&["stage-global"],json!({"slug":"compiler-guide","other_repo":repos[1],"keys":["private-0","private-1"],"summary":"Rebuild the compiler cache after upgrading the toolchain."})).await?;
    ensure!(staged["status"] == "pending" && !lab.vault.join(path).exists());
    let id = staged["id"].as_str().context("missing proposal")?;
    ensure!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    let mut cmd = lab.command("script")?;
    cmd.args(["-qec", &format!("amk publish-global {id}"), "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn()?;
    child
        .stdin
        .take()
        .context("missing review input")?
        .write_all(format!("{path}\n").as_bytes())
        .await?;
    let output = child.wait_with_output().await?;
    ensure!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("\"published\""),
        "review failed: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    ensure!(!fs::read_to_string(lab.vault.join(path))?.contains("private-"));
    ensure!(
        lab.amk(&["brief"], json!({"task":"compiler"})).await?["items"]
            .as_array()
            .context("missing items")?
            .iter()
            .any(|i| i["path"] == path)
    );
    lab.repo = repos[1].clone();
    let current = lab.amk(&["review"], json!({"key":"private-1"})).await?;
    ensure!(
        lab.amk(
            &["forget"],
            json!({"key":"private-1","checksum":current["checksum"],"apply":true})
        )
        .await?["status"]
            == "deleted"
    );
    lab.repo = repos[0].clone();
    ensure!(!lab.vault.join(path).exists());
    ensure!(lab.amk(&["brief"], json!({"task":"compiler"})).await?["items"] == json!([]));
    Ok(())
}

async fn bound_client() -> Result<Client> {
    let mut command = Command::new("amk");
    command.arg("mcp");
    Client::start(command).await
}
pub async fn mcp(action: Option<&str>) -> Result<()> {
    if let Some(action) = action {
        let session = bound_client().await?;
        let args = serde_json::from_reader(std::io::stdin().lock())?;
        let result = session
            .call(&format!("amk_{}", action.replace('-', "_")), args)
            .await?;
        println!("{result}");
        session.0.cancel().await?;
        return Ok(());
    }
    for write in [true, false] {
        let session = bound_client().await?;
        ensure!(session
            .0
            .list_all_tools()
            .await?
            .iter()
            .any(|t| t.name == "amk_brief"));
        if write {
            for (key, source) in [("mcp-contract", "fixture:03"), ("mcp-fix", "fixture:04")] {
                ensure!(session.call("amk_record",json!({"key":key,"source":source,"reason":"contract","text":"Use Atlas","op":uuid::Uuid::new_v4()})).await?["status"]=="created");
            }
        } else {
            let packet = session
                .call("amk_brief", json!({"task":"mcp-contract"}))
                .await?;
            let item = packet["items"]
                .as_array()
                .context("missing items")?
                .iter()
                .find(|i| i["key"] == "mcp-contract")
                .context("missing contract")?;
            ensure!(session.call("amk_expand",json!({"key":item["key"],"revision":item["revision"],"checksum":item["checksum"]})).await?["revision"]["source"]=="fixture:03");
        }
        session.0.cancel().await?;
    }
    Ok(())
}
pub async fn timeline(scope: &str) -> Result<()> {
    let key = "timeline-pages";
    let instant = |day: i64| {
        (chrono::DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z").unwrap()
            + chrono::Duration::days(day))
        .to_rfc3339()
    };
    let mut sections = Vec::new();
    for day in (0..100).step_by(2).chain([24]) {
        let row = json!({"id":uuid::Uuid::new_v4(),"key":key,"scope":scope,"text":format!("Decision {day}"),"reason":"fixture","source":"fixture:pages","files":[],"kind":"decision","recorded_at":"2024-01-01T00:00:00Z","valid_from":instant(day),"valid_to":instant(day+1),"supersedes":[]});
        sections.push(format!("<!-- amk:revision -->\n```json\n{row}\n```"));
    }
    async fn pipe(program: &str, args: &[&str], input: String) -> Result<Vec<u8>> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(input.as_bytes())
            .await?;
        let out = child.wait_with_output().await?;
        ensure!(out.status.success(), "{program} failed");
        Ok(out.stdout)
    }
    pipe(
        "basic-memory",
        &[
            "tool",
            "write",
            "--project",
            "atlas-lab",
            "--identifier",
            &format!("Projects/{scope}/{key}.md"),
            "--title",
            key,
        ],
        sections.join("\n\n"),
    )
    .await?;
    let query = json!({"key":key,"start":instant(0),"end":instant(100)});
    let with = |name: &str, value: Value| {
        let mut body = query.clone();
        body[name] = value;
        body
    };
    let first: Value = serde_json::from_slice(
        &pipe("amk", &["timeline"], with("limit", json!(10)).to_string()).await?,
    )?;
    let session = bound_client().await?;
    let full = session
        .call("amk_timeline", with("known_at", first["known_at"].clone()))
        .await?;
    let segments = full["segments"].as_array().context("no segments")?;
    ensure!(segments.len() == 100 && full.get("next_cursor").is_none());
    ensure!(["ok", "empty", "conflict"]
        .into_iter()
        .all(|v| segments.iter().any(|s| s["status"] == v)));
    let mut page = first.clone();
    let mut joined = Vec::new();
    for i in 0..10 {
        let rows = page["segments"].as_array().context("missing page")?;
        ensure!(rows.len() == 10 && page["known_at"] == full["known_at"]);
        joined.extend_from_slice(rows);
        if i < 9 {
            page = session
                .call("amk_timeline", with("cursor", page["next_cursor"].clone()))
                .await?;
        }
    }
    ensure!(page.get("next_cursor") == Some(&Value::Null) && joined == *segments);
    let updated=session.call("amk_record",json!({"key":key,"text":"New decision","reason":"fixture","source":"fixture:edit","op":uuid::Uuid::new_v4(),"base":full["checksum"]})).await?;
    ensure!(updated["status"] == "updated");
    ensure!(
        session
            .call("amk_timeline", with("cursor", first["next_cursor"].clone()))
            .await?
            == json!({"status":"stale","checksum":updated["checksum"]})
    );
    session.0.cancel().await?;
    Ok(())
}
