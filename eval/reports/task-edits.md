# Verified synthetic configuration edits

One deterministic reader writes a JSON setting using the first matching topic and value in its evidence. A separate verifier checks the file or the required abstention. Each case uses a fresh directory.

| Evidence | Correct edits | Correct abstentions | Complete families |
|---|---:|---:|---:|
| No memory | 0/36 | 12/12 | 0/12 |
| B | 6/36 | 1/12 | 0/12 |
| C | 33/36 | 12/12 | 11/12 |
| C with relevant passage withheld | 0/36 | 12/12 | 0/12 |
| Oracle | 36/36 | 12/12 | 12/12 |

C versus B: +79.2 percentage points, paired 95% family bootstrap interval 58.3 to 95.8 points.

C versus C with relevant passage withheld: +68.8 percentage points, paired 95% family bootstrap interval 56.2 to 75.0 points.

This fixed-format exercise measures the effect of retrieved evidence on the resulting file. Hosted model performance and transfer to unrelated coding tasks remain unmeasured.
