# Local memory validation

All measurements below use generated notes and isolated profiles. The English embedding model remains the default embedding choice. The scoped runtime remains opt-in.

| Check | Result | Interpretation |
|---|---|---|
| Hybrid passage retrieval | 33/36 positives with either scope setting. Foreign markers occurred in 44/48 broad searches and 0/48 repository-scoped searches. | Scoping improved isolation on this fixture. |
| Multilingual embedding replacement | 33/36 with either model and 0/48 foreign markers in both scoped runs. | The fixture did not establish a recall gain from switching embeddings. |
| Configuration edits and abstentions | 7/48 correct with broad evidence, 45/48 with scoped evidence and 48/48 with oracle evidence. | A fixed reader produced actual JSON edits in fresh directories. |
| Temporal retrieval and abstentions | 250/300 with scoped raw notes and 300/300 with the resolver. | A first-value reader received different packets for the same cases. Fifty randomized scope groups use one task template. |
| Managed writes and deletion | Independent writers, stale checksums, retries, code changes, an interrupted purge marker and dependent recipe deletion passed. | Local operating-system lock and backend checksum checks. |
| Reviewed global publication | Two repositories contributed independent decisions. Only the reviewed summary was published. Deleting a source also removed the publication. | Tested in a disposable local project. |
| Offline cross-Ubuntu recovery | Synthetic Markdown and an opaque deletion marker moved from Ubuntu 26.04 to Ubuntu 24.04 in LXD. Rebuilding the text index recovered a valid decision and suppressed an old snapshot. | Runtime dependencies were provisioned from the host because the guest package mirror was unreachable. |
| Clients | Codex and Copilot listed the generated MCP configurations. Two independent MCP client processes wrote and retrieved decisions across a restart. | The installed browser-backed handoff subsequently passed in both directions with the two dedicated native client profiles. |
| Repeated errors in real projects | Unmeasured. | The synthetic fixture does not establish a longitudinal reduction in mistakes. |

The temporal trial used 150 source notes. With no memory the fixed reader scored 50/300 and with oracle evidence it scored 300/300. Each of the 50 scope groups gained one correct answer in six when using temporal resolution instead of scoped raw notes. The broad variant returned evidence from other repositories and scored 1/300.

See the [retrieval](retrieval.md), [task edit](task-edits.md), [embedding comparison](multilingual.md) and [temporal comparison](temporal-comparison.json) reports for inputs, methods and breakdowns.

## Text-mode scaling

The same decision template was queried across different synthetic repositories. Each process opened one backend connection. The runs overlapped on the same host, so latency and memory figures describe that run. Timing includes query processing and the temporal resolver. The experiments used the implementation at d7f1d03.

| Corpus | Correct | p50 | p95 | Cold connection | Text indexing | Peak child RSS | SQLite files |
|---:|---:|---:|---:|---:|---:|---:|---:|
| [100](heldout-100.json) | 144/144 | 99 ms | 134 ms | 6.3 s | 7.8 s | 292.6 MiB | 1.6 MiB |
| [1,000](heldout-1000.json) | 300/300 | 88 ms | 512 ms | 6.2 s | 59.8 s | 300.7 MiB | 6.3 MiB |
| [10,000](heldout-10000.json) | 300/300 | 117 ms | 4346 ms | 5.8 s | 712.0 s | 444.1 MiB | 46.6 MiB |

The 1,000-note run met the one-second p95 target. At 10,000 notes the slowest five percent crossed four seconds. The largest initial response was 376 UTF-8 bytes at each scale.

## Graph and file signal ablations

On twelve two-link fixtures, scoped text alone and one-hop expansion each retrieved 0/12 target passages. Two-hop expansion retrieved 11/12. For the missed query, three similarly named seed notes and the first bridge filled the compact response before the remedy appeared. The graph remains opt-in. In a separate fixture, a query with no matching vocabulary retrieved the decision only when the changed-file signal was enabled. Modifying the anchored file then produced a conflict. See the [signal comparison](signals.json).

Reproduce with `cargo run --locked -p amk --example lab -- signals --out /tmp/signals.json` after building the debug resolver.

## Maintenance pilot and latency attribution

In two fresh backend sessions, direct Basic Memory text search and the AMK brief each selected the correct file for all ten repository maintenance questions. Five questions had earlier, superseded locations. Neither profile returned one of those locations in either round. The fixture records the same question as the reason for the decision, and a deterministic reader selects the last visible file instruction in the highest ranked matching packet. This measures file selection in a known repository. It does not measure a hosted model's independent task success or correction frequency during everyday work. [Individual decisions](repository-pilot.json)

| Corpus | Verified | Median | Overall p95 | Answerable p95 | Empty-result p95 |
|---|---:|---:|---:|---:|---:|
| [100 notes](query-profile-100.json) | 144/144 | 81.1 ms | 93.4 ms | 144.5 ms | 84.3 ms |
| [10,000 notes](query-profile-10000.json) | 300/300 | 109.1 ms | 4,298.1 ms | 113.7 ms | 4,424.0 ms |

The slowest 15 of 300 large-corpus queries were all expected to return empty. Dividing the sum of measured search time by the sum of elapsed time over those 15 calls attributes 99.92% to the `bm_search` call. None reached a note read or the Rust resolver. This isolates the backend call, which includes transport and server processing. Distinguishing its internal ranking, scope filtering and fallback costs requires a backend trace. These observations did not trigger a change to the production retrieval path.

## Scoped negative-search shortcut

On the same seeded 10,000-note corpus, the bounded historical-scope check preserved 300/300 exact answers and abstentions across 50 scope groups. Overall p95 changed from 4,298.1 to 235.4 ms. Empty-result p95 changed from 4,424.0 to 14.4 ms. The 50 historical negative cases avoided the upstream search. Answerable p95 increased from 113.7 to 255.1 ms in these separate runs. The optimization targets provably empty scopes and histories. Other negative queries can still incur the backend cost.

A separate probe issued six alternating hit/miss requests to a real Basic Memory 1.1.0 server on an indexed copy of the synthetic vault. It measured scoped ranking and the project index-readiness check inside the server. On a miss, the latter observes the project's files. The phase timings and the aggregate comparison are in the [negative-search report](negative-search.json). Reproduce both stages with `cargo run --locked -p amk --example lab -- heldout --notes 10000 --profile --backend-trace --out out/trace.json` using the Basic Memory environment.

The broker test uses a throwaway GNOME keyring in two private D-Bus sessions. It checks hidden enrollment, rotation, retrieval after restarting the service, handoff through a private pipe, rejection of arbitrary operations and removal. Both scoped MCP profiles exposed the access check and only the explicitly opted-in profile registered execution. These tests use synthetic credentials. A live broker-backed pass requires two enrolled provider credentials. Native browser-authenticated profiles were verified separately.

## Same-index latency and field observation

The installed `amk web-handoff` command passed Codex → Copilot and Copilot → Codex with the pilot's browser-authenticated profiles. Each direction used an unpredictable synthetic value, a disposable vault and observed MCP tool calls.

During development of the latency report, Codex recorded the analysis decision in the real repository scope. Copilot retrieved it through `amk_brief` and wrote the analysis script. The reviewed implementation preserves the specified family sampling unit, seed, replicate count, quantile definition and order split. An independent calculation using Python's `statistics.quantiles` checked the reported difference, paired median and confidence interval. The local field journal records one verified reuse for this engineering task. The synthetic handoffs and timing cases contribute zero field events.

Both retrieval versions used the same Basic Memory process, index and Rust resolver. The fixture contains 10,000 notes, 50 scope groups and 300 queries. Each version ran once per query, yielding 600 timed calls. Each order occurred equally often in every world and timeline cut. Both versions matched the oracle and returned identical packets on every query. [Raw timing pairs and source revisions](paired-latency.json)

| Queries | Count | Baseline p95 | Current p95 |
|---|---:|---:|---:|
| All | 300 | 4,276.4 ms | 122.9 ms |
| Answerable | 250 | 135.1 ms | 124.6 ms |
| Empty | 50 | 4,390.4 ms | 10.3 ms |

For answerable queries the difference in p95 (current minus baseline) was −10.5 ms. The two-sided 95% family-bootstrap interval was −67.9 to +7.0 ms across 2,000 replicates. The median of individual paired differences was +1.24 ms. With the baseline first, the p95 difference was −9.8 ms across 125 queries. With the current runtime first, it was +1.1 ms across 125 queries. These trials do not reproduce the earlier increase from 114 to 255 ms or establish a consistent speedup on answerable queries. Keep the negative-search shortcut for the verified reduction in empty-query latency. This comparison covers one host and one temporal query template.

To regenerate the table and interval from the saved data, run `cargo run --locked -p amk --example retrieval -- latency eval/reports/paired-latency.json`. To repeat the entire benchmark, use the [same-index evaluation commands](../../docs/scoped-memory.md#alternating-order-latency-comparison).
