import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { validateEvent, EVENT_VERSION } from "../dist/index.js";

const here = dirname(fileURLToPath(import.meta.url));
const fixtures = join(here, "..", "..", "..", "contracts", "v1", "fixtures");
const names = [
  "run-started.json",
  "progress-updated.json",
  "log.json",
  "run-completed.json",
  "run-failed.json",
];

test("all v1 contract fixtures validate", () => {
  for (const name of names) {
    const event = JSON.parse(readFileSync(join(fixtures, name), "utf8"));
    assert.equal(event.version, EVENT_VERSION, name);
    assert.deepEqual(validateEvent(event), [], name);
  }
});

test("contract validator handles malformed progress and overlong messages", () => {
  const base = {
    version: 1,
    event_id: "e1",
    run_id: "r1",
    type: "log",
    timestamp: "2026-12-11T10:00:00Z",
    message: "x",
  };
  assert.deepEqual(validateEvent({ ...base, progress: null }), [
    "progress must be an object when present",
  ]);
  assert.ok(
    validateEvent({ ...base, progress: [] }).includes("progress must be an object when present"),
  );
  assert.ok(
    validateEvent({ ...base, message: "x".repeat(4097) }).some((problem) =>
      problem.includes("message"),
    ),
  );
  assert.ok(
    validateEvent({ ...base, run_id: "r\u0085" }).some((problem) =>
      problem.includes("run_id"),
    ),
  );
});

test("contract validator rejects a missing run_id and unknown type", () => {
  const bad = {
    version: 1,
    event_id: "e1",
    type: "nope",
    timestamp: "2026-12-11T10:00:00Z",
    message: "x",
  };
  const problems = validateEvent(bad);
  assert.ok(problems.some((problem) => problem.includes("run_id")));
  assert.ok(problems.some((problem) => problem.includes("type")));
});
