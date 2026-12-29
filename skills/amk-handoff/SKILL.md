---
name: amk-handoff
description: "Transfer interrupted work between agents through AMK. Use when another client should resume without repeating an effect."
---

# AMK handoff

Writer — Check the target scope. If authorized use `amk_record` with kind handoff, a task key, fresh op UUID, source, reason and relevant files. Summarize the goal, verified outcome, remaining uncertainty and next read-only check. Exclude grants, handles, client IDs, screenshots and secrets. Verify the revision. Handoffs expire and cannot serve as recipe sources.

Reader — Use `amk_brief` in the same scope from the receiving client. Check the citation and current state independently. Report missing or expired context without claiming success. For interrupted SkyVektor work use skyvektor-recover. Never dispatch a second action based on a missing reply or carry a permission between clients. Report what the reader verified and what remains blocked.
