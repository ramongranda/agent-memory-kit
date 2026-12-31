# AMK Vault

Rust library for trusted local clients on Linux (persistent Secret Service collection), Windows (Credential Manager) and macOS (Keychain). The Ubuntu hosted-handoff broker uses the same Linux storage code. Its existing entries keep the `hosted-handoff` purpose and provider attributes. Service entries keep the `vault-v1` purpose and scoped identifier. No migration or re-enrollment is required. No Python runtime required.

Bind Entry to a profile, service, canonical HTTPS base and account. Use load before prompt, verify the candidate with the service before save, and use remove for explicit deletion. Only a missing entry returns Ok(None). Treat errors as unavailable storage. Never forward loaded credentials to models or logs. Client code and other programs with desktop user access are inside the trust boundary.

With jq, dbus-run-session and gnome-keyring-daemon installed, run `bash eval/vault-linux.sh` for the isolated Linux smoke test. On a disposable Windows account run `cargo test -p amk-vault -- --ignored native_roundtrip`.
