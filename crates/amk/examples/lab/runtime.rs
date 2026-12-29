//! Exercise competing writers, history repair and scheduled decisions through installed clients.
use super::*;
fn patch(mut value: Value, changes: Value) -> Value {
    value
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    value
}
fn op() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn sorted(rows: &Value) -> Vec<&str> {
    let mut ids: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}
impl Fixture {
    pub(super) async fn cli(&self, name: &str, args: Value) -> Result<Value> {
        self.amk(&[name], args).await
    }
    async fn client(&self, name: &str, args: Value) -> Result<Value> {
        Ok(serde_json::from_str(
            &self
                .run(
                    env::current_exe()?.to_str().unwrap(),
                    &["mcp", name],
                    None,
                    Some(args),
                )
                .await?,
        )?)
    }
    async fn both(&self, name: &str, args: Value) -> Result<Value> {
        let binary = self.home.path().join("amk");
        let packet: Value = serde_json::from_str(
            &self
                .run(
                    binary.to_str().context("invalid binary path")?,
                    &[name],
                    None,
                    Some(args.clone()),
                )
                .await?,
        )?;
        ensure!(self.client(name, args).await? == packet);
        Ok(packet)
    }
}
pub async fn exercise(lab: &mut Fixture) -> Result<()> {
    let binding = lab
        .amk(&["bind", "--project", "atlas-lab"], Value::Null)
        .await?;
    ensure!(lab.client("pilot-status", json!({})).await? == json!({"status":"not-started"}));
    lab.run("amk", &["pilot", "start"], None, None).await?;
    let event = op();
    let report=lab.client("pilot-log",json!({"outcome":"reused","event_id":event,"writer":"codex","reader":"copilot","expected_period":1})).await?;
    ensure!(
        report
            == lab
                .amk(
                    &[
                        "pilot", "log", "reused", &event, "--writer", "codex", "--reader",
                        "copilot"
                    ],
                    Value::Null
                )
                .await?
            && report == lab.client("pilot-status", json!({"period":1})).await?
    );
    ensure!(report["observations"] == 1 && report["reuse_directions"]["codex->copilot"] == 1);
    let history = lab.client("pilot-history", json!({"limit":1})).await?;
    ensure!(
        history
            == lab
                .amk(&["pilot", "history", "--limit", "1"], Value::Null)
                .await?
            && history["periods"][0]["observations"] == 1
    );
    let repo = lab.repo.clone();
    lab.repo = lab.home.path().join("second");
    fs::create_dir(&lab.repo)?;
    lab.run("git", &["init", "-q"], None, None).await?;
    lab.amk(&["bind", "--project", "atlas-lab"], Value::Null)
        .await?;
    lab.run("amk", &["pilot", "start"], None, None).await?;
    ensure!(lab.client("pilot-status", json!({})).await?["observations"] == 0);
    lab.repo = repo;
    ensure!(lab.cli("doctor", json!({})).await?["status"] == "ok");
    let original = json!({"key":"header","text":"Use AtlasOld","reason":"Legacy consumer","source":"fixture:01","op":op(),"files":["export.rs","unchanged.rs"]});
    let native = lab.home.path().join("amk");
    fs::copy(
        env::current_exe()?
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("amk"),
        &native,
    )?;
    let created: Value = serde_json::from_str(
        &lab.run(
            native.to_str().unwrap(),
            &["record"],
            None,
            Some(original.clone()),
        )
        .await?,
    )?;
    ensure!(
        created["status"] == "created"
            && lab.cli("record", original.clone()).await?["status"] == "unchanged"
    );
    let small = lab
        .both("brief", json!({"task":"header","budget":128}))
        .await?;
    ensure!(
        small["status"] == "empty"
            && small["empty_reason"] == "budget"
            && small.to_string().len() <= 128
    );
    let large = lab
        .both("brief", json!({"task":"header","budget":1200}))
        .await?;
    ensure!(large["status"] == "ok" && large.get("empty_reason").is_none());
    let item = &large["items"][0];
    ensure!(item["text"] == original["text"] && item["source"] == original["source"]);
    let miss = lab
        .both("brief", json!({"task":"qxzjvplk","budget":128}))
        .await?;
    ensure!(miss["status"] == "empty" && miss["empty_reason"] == "no_match");
    let mut changed = patch(
        original.clone(),
        json!({"text":"Use AtlasNew","op":op(),"base":item["checksum"]}),
    );
    let competing = patch(changed.clone(), json!({"text":"Use Other","op":op()}));
    let (a, b) = tokio::try_join!(
        lab.cli("record", changed.clone()),
        lab.cli("record", competing.clone())
    )?;
    ensure!(sorted(&json!([a["status"], b["status"]])) == ["conflict", "updated"]);
    if b["status"] == "updated" {
        changed = competing;
    }
    ensure!(
        lab.cli("record", patch(changed.clone(), json!({"op":op()})))
            .await?["status"]
            == "conflict"
    );
    ensure!(
        lab.cli(
            "expand",
            json!({"key":item["key"],"revision":item["revision"],"checksum":item["checksum"]})
        )
        .await?["status"]
            == "stale"
    );
    let header = || json!({"task":"header"});
    let updated = &lab.cli("brief", header()).await?["items"][0];
    ensure!(
        updated["text"] == changed["text"]
            && lab.cli("regressions", json!({})).await?["checked"] == 1
    );
    fs::write(lab.repo.join("export.rs"), "changed")?;
    let stale = lab.cli("brief", header()).await?;
    ensure!(
        stale["status"] == "conflict"
            && stale["conflicts"] == json!(["header"])
            && stale["conflict_details"]["header"]
                == json!({"reason":"changed_files","files":["export.rs"]})
    );
    let compact = lab
        .cli("brief", json!({"task":"header","budget":128}))
        .await?;
    ensure!(compact["conflicts"] == json!(["header"]) && compact.get("conflict_details").is_none());
    let relative = updated["path"].as_str().unwrap();
    let note = lab.vault.join(relative);
    let body = fs::read_to_string(&note)?;
    let id = changed["op"].as_str().unwrap();
    let head = &body[body
        .rfind(&format!("## {id}"))
        .context("missing revision heading")?..];
    let sibling = op();
    let third = op();
    let alternate = head
        .replace(id, &sibling)
        .replace(changed["text"].as_str().unwrap(), "Use sibling format")
        .replace("fixture:01", "fixture:sibling");
    fs::write(
        &note,
        format!("{body}\n{alternate}\n{}", head.replace(id, &third)),
    )?;
    let detail = &lab.cli("brief", header()).await?["conflict_details"]["header"];
    ensure!(
        detail["reason"] == "competing_revisions"
            && detail["revisions"] == json!(sorted(&json!([id, sibling, third])))
    );
    let before = fs::read(&note)?;
    let ordinary = patch(
        changed.clone(),
        json!({"op":op(),"base":detail["checksum"]}),
    );
    let blocked = lab.cli("record", ordinary.clone()).await?;
    ensure!(
        blocked
            == json!({"status":"conflict","revisions":detail["revisions"],"checksum":detail["checksum"]})
    );
    ensure!(
        lab.client(
            "record",
            patch(ordinary, json!({"effective":"2021-01-01T00:00:00Z"}))
        )
        .await?
            == blocked
            && fs::read(&note)? == before
    );
    let request = json!({"key":"header","checksum":detail["checksum"],"revisions":[sibling,id]});
    let compared = lab.cli("compare", request.clone()).await?;
    let rows = compared["revisions"].as_array().unwrap();
    ensure!(rows.len() == 2 && rows[0]["id"] == sibling && rows[1]["id"] == id);
    ensure!(
        rows[0]["source"] == "fixture:sibling"
            && rows[0]["text"] == "Use sibling format"
            && rows[1]["source"] == changed["source"]
            && rows[1]["text"] == changed["text"]
    );
    ensure!(rows.iter().all(|r| r["reason"] == changed["reason"]
        && r["recorded_at"].is_string()
        && r["valid_from"].is_string()
        && r["valid_to"].is_null()));
    ensure!(
        lab.cli(
            "compare",
            patch(request.clone(), json!({"checksum":updated["checksum"]}))
        )
        .await?["status"]
            == "stale"
    );
    ensure!(
        lab.cli(
            "compare",
            patch(request.clone(), json!({"revisions":[sibling,"missing"]}))
        )
        .await?["status"]
            == "empty"
    );
    let merge = patch(
        request,
        json!({"text":"Use reviewed format","reason":"Compared two consumers","source":"fixture:review","op":op()}),
    );
    let other = patch(
        merge.clone(),
        json!({"text":"Alternative concurrent decision","op":op()}),
    );
    let (a, b) = tokio::try_join!(
        lab.cli("resolve-conflict", merge.clone()),
        lab.cli("resolve-conflict", other.clone())
    )?;
    ensure!(sorted(&json!([a["status"], b["status"]])) == ["stale", "updated"]);
    let winner = if a["status"] == "updated" {
        &merge
    } else {
        &other
    };
    ensure!(lab.cli("resolve-conflict", winner.clone()).await?["status"] == "unchanged");
    let remaining = &lab.cli("brief", header()).await?["conflict_details"]["header"];
    ensure!(remaining["revisions"] == json!(sorted(&json!([winner["op"], third]))));
    async fn verify(lab: &Fixture, key: &str) -> Result<Value> {
        let r = lab.amk(&["regressions", "--key", key], Value::Null).await?;
        ensure!(r == lab.client("regressions", json!({"key":key})).await?);
        Ok(r)
    }
    ensure!(
        verify(lab, "header").await?["status"] == "pass"
            && verify(lab, "absent").await?["status"] == "empty"
            && lab.cli("regressions", json!({})).await?["status"] == "pass"
    );
    let parents = sorted(&winner["revisions"]);
    let mut extended = parents.clone();
    extended.push(&third);
    let field = |ids: &[&str]| format!("\"supersedes\":{}", json!(ids));
    let old = field(&parents);
    let new = field(&extended);
    for (from, to) in [(&old, &new), (&new, &old)] {
        let review = lab.cli("review", json!({"key":"header"})).await?;
        lab.run(
            "basic-memory",
            &[
                "tool",
                "edit",
                relative,
                "--project",
                "atlas-lab",
                "--command",
                "find_replace",
                "--find-text",
                from,
                "--content",
                to,
                "--expected-checksum",
                review["checksum"].as_str().unwrap(),
            ],
            None,
            None,
        )
        .await?;
        if from == &old {
            let failed = verify(lab, "header").await?;
            ensure!(
                failed["status"] == "fail"
                    && failed["failures"] == json!([winner["op"]])
                    && failed["failure_details"]
                        == json!([{"key":"header","revision":winner["op"],"reason":"supersession_mismatch","missing":[third],"unexpected":[]}])
            );
        }
    }
    let remaining = &lab.cli("brief", header()).await?["conflict_details"]["header"];
    let final_row = patch(
        merge.clone(),
        json!({"revisions":remaining["revisions"],"checksum":remaining["checksum"],"op":op(),"text":"Use final format"}),
    );
    ensure!(lab.client("resolve-conflict", final_row.clone()).await?["status"] == "updated");
    let final_brief = lab.cli("brief", header()).await?;
    ensure!(
        final_brief["status"] == "ok" && final_brief["items"][0]["revision"] == final_row["op"]
    );
    let reviewed = lab.cli("review", json!({"key":"header"})).await?;
    let ids: Vec<_> = reviewed["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["id"])
        .collect();
    ensure!(
        sorted(&json!(ids))
            == sorted(&json!([
                original["op"],
                id,
                sibling,
                third,
                winner["op"],
                final_row["op"]
            ]))
    );
    let remove = json!({"key":"header","checksum":reviewed["checksum"]});
    ensure!(lab.cli("forget", remove.clone()).await?["status"] == "preview");
    let scope = binding["scope"].as_str().unwrap();
    let marker = format!("forgotten-{:x}", Sha256::digest(format!("{scope}/header")));
    fs::write(
        lab.home
            .path()
            .join(".config/agent-memory-kit/state")
            .join(marker),
        "",
    )?;
    ensure!(lab.cli("brief", header()).await?["items"] == json!([]));
    ensure!(
        lab.cli("forget", patch(remove, json!({"apply":true})))
            .await?["status"]
            == "deleted"
            && lab.cli("record", original.clone()).await?["status"] == "forgotten"
            && lab.cli("brief", header()).await?["items"] == json!([])
    );
    lab.run(env::current_exe()?.to_str().unwrap(), &["mcp"], None, None)
        .await?;
    ensure!(lab.cli("propose",json!({"name":"export-fix","keys":["mcp-contract","mcp-fix"],"counterexample":"When the exporter is disabled"})).await?["status"]=="proposed");
    let recipe = || json!({"name":"export-fix"});
    ensure!(lab.cli("recipe", recipe()).await?["status"] == "review");
    let view = lab.run("amk", &["inspect"], None, None).await?;
    ensure!(view.contains("export-fix") && view.contains("review"));
    let source = lab.cli("review", json!({"key":"mcp-fix"})).await?;
    lab.cli(
        "forget",
        json!({"key":"mcp-fix","checksum":source["checksum"],"apply":true}),
    )
    .await?;
    ensure!(lab.cli("recipe", recipe()).await?["status"] == "empty");
    schedule(lab, scope, original).await?;
    lab.run(
        env::current_exe()?.to_str().unwrap(),
        &["timeline", scope],
        None,
        None,
    )
    .await?;
    Ok(())
}
async fn schedule(lab: &Fixture, scope: &str, original: Value) -> Result<()> {
    let today = patch(original, json!({"key":"schedule","files":[],"op":op()}));
    let initial = lab.cli("record", today.clone()).await?;
    let boundary = "2099-01-02T00:00:00.000000001Z";
    let next_week = "2099-01-09T00:00:00Z";
    let later=lab.cli("record",patch(today.clone(),json!({"text":"Week two","effective":next_week,"op":op(),"base":initial["checksum"]}))).await?;
    let future = patch(
        today.clone(),
        json!({"text":"Future A","effective":boundary,"op":op(),"base":later["checksum"]}),
    );
    let scheduled = lab.cli("record", future.clone()).await?;
    let relative = format!("Projects/{scope}/schedule.md");
    let note = lab.vault.join(&relative);
    let content = fs::read_to_string(&note)?;
    let id = future["op"].as_str().unwrap();
    let branch = &content[content
        .rfind(&format!("## {id}"))
        .context("missing future branch")?..];
    let other = op();
    lab.run(
        "basic-memory",
        &[
            "tool",
            "edit",
            &relative,
            "--project",
            "atlas-lab",
            "--command",
            "append",
            "--expected-checksum",
            scheduled["checksum"].as_str().unwrap(),
            "--content",
            &branch.replace(id, &other).replace("Future A", "Future B"),
        ],
        None,
        None,
    )
    .await?;
    let ids = json!(sorted(&json!([id, other])));
    let query = |when: &str| json!({"task":"schedule","valid_at":when});
    let before = fs::read(&note)?;
    ensure!(
        lab.cli("brief", query(boundary)).await?["conflict_details"]["schedule"]["revisions"]
            == ids
    );
    let snapshot = lab.cli("review", json!({"key":"schedule"})).await?;
    let compare = |sum: &Value| json!({"key":"schedule","revisions":ids,"checksum":sum});
    let compared = lab.cli("compare", compare(&snapshot["checksum"])).await?;
    ensure!(
        lab.cli(
            "record",
            patch(future, json!({"base":snapshot["checksum"],"op":op()}))
        )
        .await?
            == json!({"status":"conflict","revisions":ids,"checksum":snapshot["checksum"]})
            && fs::read(&note)? == before
    );
    let corrected = lab
        .cli(
            "record",
            patch(
                today,
                json!({"text":"Correct today","base":snapshot["checksum"],"op":op()}),
            ),
        )
        .await?;
    ensure!(corrected["status"] == "updated");
    let last = "2099-01-02T00:00:00Z";
    let check = |packet: Value, rev: &Value| {
        packet["status"] == "ok"
            && packet["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["key"] == "schedule" && &r["revision"] == rev)
    };
    ensure!(check(
        lab.cli("brief", query(last)).await?,
        &corrected["revision"]
    ));
    let at = lab.cli("brief", query(boundary)).await?;
    ensure!(at["conflict_details"]["schedule"]["revisions"] == ids);
    let mut resolution = patch(
        compare(&compared["checksum"]),
        json!({"effective":boundary,"text":"Reviewed format","reason":"Both importers accept it","source":"fixture:schedule-review","op":op()}),
    );
    let history = fs::read(&note)?;
    ensure!(
        lab.cli("resolve-conflict", resolution.clone()).await?["status"] == "stale"
            && fs::read(&note)? == history
    );
    let fresh = lab
        .cli(
            "compare",
            compare(&at["conflict_details"]["schedule"]["checksum"]),
        )
        .await?;
    resolution["checksum"] = fresh["checksum"].clone();
    ensure!(
        lab.cli(
            "resolve-conflict",
            patch(resolution.clone(), json!({"effective":next_week}))
        )
        .await?["status"]
            == "stale"
    );
    let result = lab.client("resolve-conflict", resolution.clone()).await?;
    ensure!(
        result["status"] == "updated"
            && lab.cli("resolve-conflict", resolution).await?["status"] == "unchanged"
    );
    for (when, row) in [(last, &corrected), (boundary, &result), (next_week, &later)] {
        ensure!(check(
            lab.cli("brief", query(when)).await?,
            &row["revision"]
        ));
    }
    let schedule = lab
        .cli(
            "timeline",
            json!({"key":"schedule","start":"2099-01-01T00:00:00Z","end":"2099-01-10T00:00:00Z"}),
        )
        .await?;
    let ids: Vec<_> = schedule["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["revision"])
        .collect();
    ensure!(
        ids == [
            &corrected["revision"],
            &result["revision"],
            &later["revision"]
        ] && schedule["checksum"] == result["checksum"]
            && schedule["segments"][1]["start"] == boundary
    );
    Ok(())
}
