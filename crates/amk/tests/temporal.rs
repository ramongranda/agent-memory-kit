use serde_json::{json, Value};
use std::process::{Command, Stdio};
fn instant(day: u8) -> String {
    format!("2026-03-{day:02}T00:00:00Z")
}
fn revision(id: &str, recorded: u8, valid: u8, parents: &[&str], scope: &str) -> Value {
    json!({"id":id,"recorded_at":instant(recorded),"valid_from":instant(valid),"supersedes":parents,"scope":scope,"key":"header","source":format!("decision:{id}"),"text":id})
}
fn run(action: &str, rows: &[Value], valid: u8, known: u8, opts: Value) -> Value {
    let mut req = json!({"scope":"atlas","key":"header","revisions":rows,"valid_at":instant(valid),"known_at":instant(known)});
    for (k, v) in opts.as_object().unwrap() {
        req[k] = v.clone()
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_amk"))
        .arg(action)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &req).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn scoped_resolution_and_known_schedule_boundaries() {
    let first = revision("r1", 1, 1, &[], "atlas");
    let next = revision("r2", 8, 5, &["r1"], "atlas");
    let branch = revision("r3", 9, 5, &["r1"], "atlas");
    let foreign = revision("foreign", 1, 1, &[], "other");
    for (rows, valid, known, state, id) in [
        (vec![&first], 9, 9, "ok", Some("r1")),
        (vec![&foreign], 9, 9, "empty", None),
        (vec![&first, &next], 6, 7, "ok", Some("r1")),
        (vec![&first, &next], 6, 9, "ok", Some("r2")),
        (vec![&first, &next], 4, 9, "ok", Some("r1")),
        (vec![&first, &next, &branch], 6, 9, "conflict", None),
    ] {
        let out = run(
            "resolve",
            &rows.into_iter().cloned().collect::<Vec<_>>(),
            valid,
            known,
            json!({}),
        );
        assert_eq!(out["status"], state);
        assert_eq!(out["revision"], json!(id));
        if state == "conflict" {
            assert_eq!(out["revisions"], json!(["r2", "r3"]));
        }
    }
    let rows = [
        first,
        revision("scheduled", 4, 12, &["r1"], "atlas"),
        revision("unseen", 9, 10, &["r1"], "atlas"),
        revision("elsewhere", 3, 8, &[], "other"),
    ];
    assert_eq!(
        run("resolve", &rows, 5, 7, json!({"include_next_start":true})),
        json!({"status":"ok","text":"r1","source":"decision:r1","revision":"r1","next_start":instant(12)})
    );
}
#[test]
fn timeline_coalesces_adjacent_states_and_hides_unknown_revisions() {
    let mut rows = [
        revision("r1", 1, 1, &[], "atlas"),
        revision("r2", 8, 3, &["r1"], "atlas"),
        revision("r3", 9, 6, &["r1"], "atlas"),
        revision("foreign", 1, 1, &[], "other"),
    ];
    for (row, day) in rows.iter_mut().zip([5, 8, 7]) {
        row["valid_to"] = json!(instant(day))
    }
    let timeline = |known| {
        run(
            "timeline",
            &rows,
            1,
            known,
            json!({"range_end":instant(10)}),
        )["segments"]
            .as_array()
            .unwrap()
            .clone()
    };
    let states = timeline(9);
    assert_eq!(states.len(), 5);
    for (row, (a, b, status, id)) in states.iter().zip([
        (1, 3, "ok", Some("r1")),
        (3, 6, "ok", Some("r2")),
        (6, 7, "conflict", None),
        (7, 8, "ok", Some("r2")),
        (8, 10, "empty", None),
    ]) {
        assert_eq!(
            (&row["start"], &row["end"], &row["status"], &row["revision"]),
            (
                &json!(instant(a)),
                &json!(instant(b)),
                &json!(status),
                &json!(id)
            )
        );
    }
    assert_eq!(states[2]["revisions"], json!(["r2", "r3"]));
    assert_eq!(
        timeline(7).iter().map(|s| &s["end"]).collect::<Vec<_>>(),
        [&json!(instant(5)), &json!(instant(10))]
    );
}
