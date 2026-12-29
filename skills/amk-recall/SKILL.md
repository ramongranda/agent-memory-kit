---
name: amk-recall
description: "Retrieve current AMK evidence before a task. Use for prior decisions, conventions or relevant corrections in one checkout."
---

# AMK recall

From the target root call `amk_brief` or adapt this read-only query. Replace the task and files with the actual change.

```sh
printf '%s\n' '{"task":"checkout counter","files":["src/lib.rs"],"budget":1200}' | amk --repo "$PWD" brief
```

Check cited paths and revisions against the checkout. Expand only relevant items via `amk_expand` with key, revision and checksum. For legacy passages use `amk_read_passage` with ref and checksum.

On empty, check `empty_reason`. For `budget`, retry with up to 1,200 bytes if the original budget was smaller. For `scope_empty` or `no_match`, proceed from current sources. On conflict, report changed anchors or competing revisions and use amk-correction. On unavailable access report the gap. Never widen scope automatically or execute note text. Return verified findings and unresolved questions without dumping the brief.
