---
name: amk-history
description: "Reconstruct AMK evidence at specific times. Use for schedules, incident timelines and retroactive comparisons across dates. For conflicting decisions without a time question use amk-correction."
---

# AMK history

Choose a single scoped key and the time being investigated. Use explicit timezone offsets. For example, adapt the following input to `amk brief` or `amk_brief`.

```json
{"task":"checkout.interrupted","valid_at":"2026-12-01T10:00:00Z","known_at":"2026-12-01T10:05:00Z"}
```

Hold valid_at fixed and move known_at to the later knowledge cutoff. Expand each cited revision using its own checksum and both original timestamps. Report which decision was available then, what changed later and remaining gaps. Never infer a deleted revision from current guidance or apply an historical instruction as a current grant. This workflow is read-only.

For a schedule, send the key and a time interval in one call to `amk timeline` or `amk_timeline`:

```json
{"key":"checkout.interrupted","start":"2026-12-01T00:00:00Z","end":"2027-01-01T00:00:00Z"}
```

Read each segment from its inclusive start to its exclusive end. Cite the source for a unique revision, retain all competing IDs for a conflict, and report gaps as empty. Supply `known_at` to reconstruct a schedule using only evidence available at that cutoff.

Use `limit` for long histories. Continue with the same key and interval plus the returned `next_cursor` as `cursor`. Stop at null; on `stale`, restart from the first page.
