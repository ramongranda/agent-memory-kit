# Scoped passage retrieval

| Variant | Model | Mode | Cases | Required marker recovered | Foreign marker returned | Median ms |
|---|---|---|---:|---:|---:|---:|
| C | bge-small-en-v1.5 | hybrid | 48 | 33/36 | 0 | 169.6 |
| C | sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2 | hybrid | 48 | 33/36 | 0 | 65.0 |

The 12 topics have four synthetic worlds each. This measures scope filtering and passage retrieval. Historical changes, abstention by a reader and coding task success require separate evaluations.
