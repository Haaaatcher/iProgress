import assert from "node:assert/strict";
import { test } from "node:test";
import { createClient } from "../dist/index.js";

function recorder(handler) {
  const events = [];
  const fetchImpl = async (url, init) => {
    const event = JSON.parse(init.body);
    events.push(event);
    if (handler) return handler(event, events.length);
    return new Response("{}", { status: 202 });
  };
  return { events, fetchImpl };
}

test("events are delivered in order and complete carries final progress", async () => {
  const { events, fetchImpl } = recorder();
  const client = createClient({ token: "test-token", fetchImpl });
  const run = client.start({ title: "Index files", total: 10, unit: "files" });
  run.progress(5, 10, "files", "Halfway");
  run.log("Checking links");
  await run.complete("All done");

  assert.deepEqual(
    events.map((event) => event.type),
    ["run.started", "progress.updated", "log", "run.completed"],
  );
  assert.equal(events[0].run_id, run.id);
  assert.equal(events[0].message, "Index files");
  assert.equal(events[1].progress.current, 5);
  assert.equal(events[3].progress.current, 10);
  assert.equal(events[3].progress.total, 10);
  assert.equal(client.queued, 0);
});

test("start options are validated before any event is queued", () => {
  const client = createClient({ token: "t", fetchImpl: async () => new Response("{}") });
  assert.throws(() => client.start({ title: "x", total: 0 }), RangeError);
  assert.throws(() => client.start({ title: "x", total: 3, current: 4 }), RangeError);
  assert.throws(() => client.start({ title: "   " }), RangeError);
  assert.equal(client.queued, 0);
});

test("transient failures are retried and then delivered", async () => {
  let attempts = 0;
  const seen = [];
  const client = createClient({
    token: "t",
    fetchImpl: async (_url, init) => {
      attempts += 1;
      seen.push(JSON.parse(init.body).type);
      if (attempts < 3) throw new Error("connection refused");
      return new Response("{}", { status: 202 });
    },
  });
  const run = client.start({ title: "Retry me" });
  run.log("hello");
  assert.equal(await client.flush(3000), true);
  assert.ok(attempts >= 3, `attempts=${attempts}`);
  assert.equal(seen[seen.length - 1], "log");
});

test("bounded queue drops old progress but keeps the terminal event", async () => {
  const { events, fetchImpl } = recorder();
  const client = createClient({ token: "t", fetchImpl });
  const run = client.start({ title: "Flood" });
  for (let i = 0; i < 400; i += 1) {
    run.progress(i, 400, "items", `step ${i}`);
  }
  await run.complete("done");
  assert.ok(events.length <= 257, `events=${events.length}`);
  assert.equal(events[0].type, "run.started");
  assert.equal(events[events.length - 1].type, "run.completed");
  assert.ok(client.droppedCount > 0);
});

test("queue-full eviction while an event is in flight does not skip queued events", async () => {
  const sent = [];
  let releaseHold;
  let holdStarted;
  const holdSeen = new Promise((resolve) => {
    holdStarted = resolve;
  });
  const fetchImpl = async (_url, init) => {
    const event = JSON.parse(init.body);
    sent.push(event.message);
    if (event.message === "hold") {
      holdStarted();
      await new Promise((resolve) => {
        releaseHold = resolve;
      });
    }
    return new Response("{}", { status: 202 });
  };
  const client = createClient({ token: "t", fetchImpl });
  const run = client.start({ title: "Race" });
  // Let run.started finish so the next event is alone at the queue head.
  await new Promise((resolve) => setTimeout(resolve, 20));
  run.progress(1, 1000, "items", "hold");
  // Keep a referenced handle (flush's timeout) on the event loop while the
  // in-flight event is held; the delivery pump itself runs on an unref'ed timer.
  const flushed = client.flush(5000);
  await holdSeen;
  for (let i = 0; i < 256; i += 1) run.log(`log-${i}`);
  run.log("log-trigger");

  releaseHold();
  assert.equal(await flushed, true);
  assert.equal(client.droppedCount, 1);
  assert.equal(sent[0], "Race");
  assert.ok(sent.includes("hold"));
  const logs = sent.filter((message) => message.startsWith("log-"));
  assert.equal(logs.length, 256);
  assert.ok(!logs.includes("log-0"));
});

test("a 409 is treated as a late event and dropped quietly", async () => {
  const warnings = [];
  const client = createClient({
    token: "t",
    warn: (message) => warnings.push(message),
    fetchImpl: async () => new Response('{"error":"finished"}', { status: 409 }),
  });
  const run = client.start({ title: "Late" });
  run.log("after finish");
  assert.equal(await client.flush(2000), true);
  assert.deepEqual(warnings, []);
});
