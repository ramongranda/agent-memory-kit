---
name: amk-history
description: "Reconstruct evidence at two AMK knowledge cutoffs. Use for incidents, retroactive corrections and historical comparisons."
---

# AMK history

Choose a single scoped key and the time being investigated. Use explicit timezone offsets. For example, adapt the following input to `amk brief` or `amk_brief`.

```json
{"task":"checkout.interrupted","valid_at":"2026-12-01T10:00:00Z","known_at":"2026-12-01T10:05:00Z"}
```

Hold valid_at fixed and move known_at to the later knowledge cutoff. Expand each cited revision using its own checksum and both original timestamps. Report which decision was available then, what changed later and remaining gaps. Never infer a deleted revision from current guidance or apply an historical instruction as a current grant. This workflow is read-only.
