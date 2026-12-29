---
name: amk-correction
description: "Revise AMK evidence and resolve competing revisions. Use for user corrections, stale anchors or checksum conflicts."
---

# AMK corrections

Read the current key via `amk review` with JSON on stdin. Distinguish changed files from competing revisions. Recheck changed files before proposing revised guidance.

For a confirmed correction call `amk_record` with the last checksum in base, a new operation UUID and a sourced explanation. Set effective only for an explicitly dated retroactive correction. Preserve the difference between confirmed facts and hypotheses.

When revisions compete, pass key, revisions and checksum to `amk_compare` or `amk compare`. Show the meaningful differences privately. Only resolve a decision the user has authorized. Use `amk_resolve_conflict` or `amk resolve-conflict` with the reviewed IDs, comparison checksum, text, reason, source, files and a new op. On drift compare again. Re-read the brief and rerun the affected regression with ECC ai-regression-testing when available.
