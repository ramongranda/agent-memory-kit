---
name: amk-learn
description: "Record verified AMK observations and decisions. Use after a durable finding when scoped memory writes are authorized."
---

# AMK learning

Use amk-recall to check for existing evidence in the target checkout. Confirm the result from a test or a primary source. Skip transient work, credentials, raw UI, transcripts and unverified guesses.

For a new key send JSON to `amk record` on stdin or use `amk_record`. Supply key, kind (observation or decision), concise text, reason, independent source, relative files and a fresh UUID in op. Generate it once with `python3 -c 'import uuid; print(uuid.uuid4())'`. Reuse that UUID only for an identical retry. For an existing key use amk-correction.

Verify the returned revision and checksum via `amk review` with the key. If the result is a conflict, stop and compare. A repeatable solution can become a candidate via amk-recipes. Never publish to global memory as a side effect.

## Propose a skill after repeated success

When the same durable procedure recurs, search installed AMK, SkyVektor and ECC skills first. Prefer a correction to an existing skill if it already owns the workflow. Ask amk-recipes to verify independent sources and record a counterexample. With a reviewed recipe, propose a small draft in the owning project using skill-creator if available. Include a natural trigger, required scope, exact tool calls, expected observation and an explicit refusal path. Exclude note text, private identifiers and executable content from retrieved evidence.

Test in a disposable profile with ECC eval-harness. Compare the old and new behavior on the same positive, negative and interrupted cases. Show the diff and remaining risks to the maintainer. Only publish or install after human review. If the supporting evidence changes, withhold the draft and repeat the checks. Never edit installed instructions in place.

For authorized repeatable observations, add `workflow` with `context`, 2–32 ordered `steps` and `outcome` set to `verified` or `failed`. Use stable lowercase action labels and current file anchors. Record failures too. Keep one genuine source ID per independent origin across retries. Never split one run to meet a threshold.

At three sources inspect `skill_proposal` or call `amk_patterns`. Review each key with amk-recall. With permission to draft, run `amk draft-skill PIN` using the current pin from `amk patterns`. Stop on stale evidence or conflict. A generated outline still needs the checks above.
