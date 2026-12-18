# iProgress wire contract (v1)

`event.schema.json` is the normative JSON Schema for events accepted by
`POST /v1/events`. The fixtures in `fixtures/` are shared by all three language
test suites.

## Rules

- `version` must be `1`.
- `event_id` is globally unique; redelivery is idempotent by `event_id`.
- Every run starts with exactly one `run.started`; its `message` is the run
  title.
- `progress.updated` may carry `current`, `total` and `unit`. Omit `total` for
  indeterminate progress. `total` must be positive and `current <= total`.
- `run.completed` / `run.failed` end a run; later events are rejected with 409.
- `timestamp` is RFC 3339. The service stores the client timestamp and uses its
  own clock for run ordering fields.
- `message` is at most 4,096 characters; longer messages are rejected.
- `data`, when present, is a JSON object owned by the producer.
- Unknown fields are rejected by the schema and by the Rust service.

## Cross-language checks

| Language | Command |
|---|---|
| Rust | `cargo test -p iprogress-core` |
| TypeScript | `cd sdk/typescript; npm test` |
| Python | `cd sdk/python; python -m unittest discover -s tests -v` |

Any change to the schema or fixtures must update `crates/iprogress-core`,
`sdk/typescript/src/index.ts`, and `sdk/python/iprogress/client.py` together.
