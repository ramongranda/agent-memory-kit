//! Assemble a ranked, byte-bounded context packet for CLI and MCP callers.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Candidates {
    items: Vec<(f64, Value)>,
    conflicts: BTreeMap<String, Value>,
    budget: usize,
    mode: String,
    degraded: Vec<String>,
    has_paths: bool,
}

impl Candidates {
    pub fn packet(mut self) -> Value {
        let fits = |v: &Value| v.to_string().len() <= self.budget;
        let mut answer = json!({"status":"empty","items":[],"conflicts":[],"mode":self.mode,"degraded":self.degraded});
        let has_items = !self.items.is_empty();
        if !self.conflicts.is_empty() {
            answer["status"] = json!("conflict");
        }
        let mut included = Vec::new();
        for key in self.conflicts.keys() {
            let mut trial = answer.clone();
            trial["conflicts"].as_array_mut().unwrap().push(json!(key));
            if fits(&trial) {
                answer = trial;
                included.push(key);
            }
        }
        fn label(item: &Value) -> &str {
            item.get("key")
                .unwrap_or(&item["path"])
                .as_str()
                .unwrap_or("")
        }
        self.items
            .sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| label(x).cmp(label(y))));
        for (_, item) in self.items {
            let mut trial = answer.clone();
            if self.conflicts.is_empty() {
                trial["status"] = json!("ok");
            }
            trial["items"].as_array_mut().unwrap().push(item);
            if fits(&trial) {
                answer = trial;
                if answer["items"].as_array().unwrap().len() == 5 {
                    break;
                }
            }
        }
        for key in included {
            let mut trial = answer.clone();
            trial["conflict_details"][key] = self.conflicts[key].clone();
            if fits(&trial) {
                answer = trial;
            }
        }
        if answer["status"] == "empty" {
            answer["empty_reason"] = json!(if has_items {
                "budget"
            } else if self.has_paths {
                "no_match"
            } else {
                "scope_empty"
            });
        }
        answer
    }
}
