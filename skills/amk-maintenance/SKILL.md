---
name: amk-maintenance
description: "Audit AMK scope health and stale references. Use for memory hygiene, regression checks or explicit withdrawal requests."
---

# AMK maintenance

From the intended checkout run `amk doctor`, `amk inspect` and `amk regressions`. Summarize categories and affected keys privately. Review suspected duplicates against sources. Similar prose alone does not establish duplication. Use amk-correction for changed anchors.

For an explicit withdrawal, review the exact key and checksum. Preview `amk forget` with those two fields on stdin. Explain dependent recipes and backup limits. Only apply when deletion of that specific history is authorized, by adding `"apply":true` to the same checked request. Stop on checksum changes. Verify missing evidence and withdrawn recipes afterwards. Preserve deletion markers and never restore withdrawn guidance through an old skill.
