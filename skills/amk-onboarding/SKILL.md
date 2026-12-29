---
name: amk-onboarding
description: "Connect a Git checkout to an approved AMK project. Use when onboarding a repository or configuring a new client."
---

# AMK onboarding

1. Run `git rev-parse --show-toplevel` and `git rev-parse --git-common-dir`. Worktrees share a binding. Check `amk doctor` from that root before making changes.
2. Preserve any existing binding. If unbound, confirm the intended vault project from the user's instructions and check `amk bind --help`. Only with authorization run `amk bind --project "$PROJECT"` using the chosen project. Never guess an existing scope UUID.
3. Run `amk doctor` and a read-only amk-recall query. An empty result can be a healthy new scope.
4. For a requested separate client profile use `amk client-profile "$NEW_DIRECTORY"` with a fresh private destination. Verify the client exposes amk_brief. Report binding and client discovery separately. Keep profiles out of Git.
