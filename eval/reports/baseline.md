# Initial local measurements

The disposable project `atlas-lab` passed a write, process restart, text search, read with checksum and graph context request with Basic Memory 1.1.0. Both sessions used the real stdio server. This measures connectivity and text recall for one synthetic note.

Run from the checkout with the uv-installed Basic Memory executable on PATH.

```bash
cargo run --locked -p amk --example lab -- probe --project atlas-lab
cargo build --locked
cargo test --locked -p amk --test temporal
```

All six decision-resolution cases passed on the Ubuntu development machine. They cover a current value, another repository, retroactive corrections, historical knowledge and conflicting branches. The standalone `amk resolve` command accepts JSON on stdin. The fixture generator in `crates/amk/tests/temporal.rs` shows the schema. Callers must supply the complete revision history of a key and resolve their trusted scope before calling it.

The full paired retrieval benchmark, model comparison, end-to-end agent task success, resource measurements and live client integration remain unmeasured.
