import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import {
  HttpError,
  IProgressService,
  NoTokenError,
  ProgressController,
  SseParser,
  defaultDataDir,
  formatCount,
  formatElapsed,
  percentLabel,
  progressBar,
  progressFraction,
  readToken,
  resolveBaseUrl,
  resolvePluginConfig,
  singleLine,
  truncate,
} from "../dist/core.js";

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

test("defaultDataDir follows env and platform conventions", () => {
  assert.equal(
    defaultDataDir({ IPROGRESS_DATA_DIR: "D:/custom" }, "win32"),
    "D:/custom",
  );
  assert.equal(
    defaultDataDir({ LOCALAPPDATA: "C:/Users/me/AppData/Local" }, "win32"),
    join("C:/Users/me/AppData/Local", "iProgress"),
  );
  assert.equal(
    defaultDataDir({ XDG_DATA_HOME: "/home/me/.local/share" }, "linux"),
    join("/home/me/.local/share", "iprogress"),
  );
  assert.equal(
    defaultDataDir({ HOME: "/home/me" }, "linux"),
    join("/home/me", ".local", "share", "iprogress"),
  );
});

test("resolveBaseUrl honors IPROGRESS_URL, IPROGRESS_PORT and overrides", () => {
  assert.equal(resolveBaseUrl({}, undefined), "http://127.0.0.1:43127");
  assert.equal(resolveBaseUrl({ IPROGRESS_PORT: "51234" }, undefined), "http://127.0.0.1:51234");
  assert.equal(
    resolveBaseUrl({ IPROGRESS_URL: "http://127.0.0.1:9000/" }, undefined),
    "http://127.0.0.1:9000",
  );
  assert.equal(
    resolveBaseUrl({ IPROGRESS_URL: "http://127.0.0.1:9000" }, "http://127.0.0.1:7000/"),
    "http://127.0.0.1:7000",
  );
});

test("resolvePluginConfig applies defaults and clamps lease settings", () => {
  const config = resolvePluginConfig(
    { clientId: "client-1", leaseTtlSeconds: 99, leaseIntervalMs: 20, renderFreshMs: 120 },
    { IPROGRESS_DATA_DIR: "/tmp/iprogress-test", IPROGRESS_TOKEN: "env-token" },
    "linux",
  );
  assert.equal(config.enabled, true);
  assert.equal(config.host, "opencode");
  assert.equal(config.clientId, "client-1");
  assert.equal(config.dataDir, "/tmp/iprogress-test");
  assert.equal(config.token, "env-token");
  assert.equal(config.leaseTtlSeconds, 10);
  assert.equal(config.leaseIntervalMs, 20);
  assert.equal(config.renderFreshMs, 120);
  assert.equal(config.maxVisibleRuns, 3);
});

test("readToken prefers configured token and falls back to the data dir file", () => {
  const dir = mkdtempSync(join(tmpdir(), "iprogress-plugin-"));
  try {
    assert.equal(readToken({ dataDir: dir }), undefined);
    writeFileSync(join(dir, "token"), "  file-token\n", "utf8");
    assert.equal(readToken({ dataDir: dir }), "file-token");
    assert.equal(readToken({ dataDir: dir, token: "override" }), "override");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("SseParser handles chunk boundaries, CRLF, comments and multiline data", () => {
  const parser = new SseParser();
  const events = [];
  events.push(...parser.push(": keep-alive\r\n"));
  events.push(...parser.push("event: snap"));
  events.push(...parser.push("shot\r\ndata: {\"a\":"));
  events.push(...parser.push("1}\r\n\r\nevent: run\ndata: one\ndata: two\n\n"));
  events.push(...parser.end());
  assert.deepEqual(events, [
    { event: "snapshot", data: "{\"a\":1}" },
    { event: "run", data: "one\ntwo" },
  ]);
});

test("formatting helpers cover known and indeterminate progress", () => {
  assert.equal(singleLine("  hello \n world\t "), "hello world");
  assert.equal(truncate("abcdef", 4), "abcd…");
  assert.equal(truncate("进度条测试", 6), "进度条…");
  assert.equal(progressFraction({ current: 5, total: 10 }), 0.5);
  assert.equal(progressFraction({ current: 5 }), null);
  assert.equal(percentLabel({ current: 1, total: 4 }), "25%");
  assert.equal(percentLabel({ current: 1 }), "Working");
  assert.equal(formatCount({ current: 3, total: 10, unit: "files" }), "3 / 10 files");
  assert.equal(formatCount({ current: 3, unit: "pages" }), "3 pages processed");
  assert.equal(formatCount(undefined), "Starting…");
  assert.equal(progressBar({ current: 5, total: 10 }, 10, 0), "█████░░░░░");
  const indeterminate = progressBar({ current: 1 }, 10, 0);
  assert.equal(indeterminate.length, 10);
  assert.ok(indeterminate.includes("█"));
  const now = Date.parse("2026-01-01T00:00:00Z");
  assert.equal(formatElapsed("2026-01-01T00:00:00Z", now + 42_000), "42s");
  assert.equal(formatElapsed("2026-01-01T00:00:00Z", now + 125_000), "2m 05s");
});

function sampleRun(id, overrides = {}) {
  const now = new Date().toISOString();
  return {
    run_id: id,
    title: `Run ${id}`,
    status: "running",
    started_at: now,
    updated_at: now,
    message: `Working on ${id}`,
    progress: { current: 1, total: 4, unit: "steps" },
    seq: 1,
    event_count: 1,
    ...overrides,
  };
}

test("IProgressService uses bearer auth and posts lease payloads", async () => {
  const requests = [];
  const fetchImpl = async (url, init) => {
    requests.push({ url, init });
    if (url.endsWith("/v1/ui-snapshot")) {
      return new Response(JSON.stringify({ generated_at: "now", runs: [], active_count: 0 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    }
    return new Response(
      JSON.stringify({
        lease: { host: "opencode", client_id: "c1", expires_at: "soon" },
      }),
      { status: 200, headers: { "content-type": "application/json" } },
    );
  };
  const config = resolvePluginConfig({ clientId: "c1", token: "tok" }, {}, "linux");
  const service = new IProgressService(config, fetchImpl);
  const snapshot = await service.snapshot();
  assert.equal(snapshot.active_count, 0);
  assert.equal(requests[0].url, "http://127.0.0.1:43127/v1/ui-snapshot");
  assert.equal(requests[0].init.headers.Authorization, "Bearer tok");

  const lease = await service.postLease({ host: "opencode", client_id: "c1", ttl_seconds: 3 });
  assert.equal(lease.client_id, "c1");
  assert.equal(requests[1].url, "http://127.0.0.1:43127/v1/ui-clients/lease");
  assert.equal(requests[1].init.method, "POST");
  assert.deepEqual(JSON.parse(requests[1].init.body), {
    host: "opencode",
    client_id: "c1",
    ttl_seconds: 3,
  });
});

test("IProgressService reports missing token and HTTP errors", async () => {
  const config = resolvePluginConfig({ dataDir: join(tmpdir(), "missing-iprogress-dir") }, {}, "linux");
  const service = new IProgressService(config, async () => new Response("", { status: 200 }));
  await assert.rejects(() => service.snapshot(), NoTokenError);

  const authConfig = resolvePluginConfig({ token: "bad" }, {}, "linux");
  const denied = new IProgressService(
    authConfig,
    async () =>
      new Response(JSON.stringify({ error: "missing or invalid bearer token", code: "unauthorized" }), {
        status: 401,
      }),
  );
  await assert.rejects(
    () => denied.snapshot(),
    (error) => error instanceof HttpError && error.status === 401 && error.code === "unauthorized",
  );
});

test("IProgressService parses a streamed SSE response", async () => {
  const encoder = new TextEncoder();
  const chunks = [
    "event: snapshot\ndata: {\"runs\":[]}\n\n",
    "event: run\ndata: {\"run_id\":\"r1\"}\n\n",
  ];
  const body = new ReadableStream({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
      controller.close();
    },
  });
  const service = new IProgressService(
    resolvePluginConfig({ token: "tok" }, {}, "linux"),
    async () => new Response(body, { status: 200 }),
  );
  const events = [];
  let opened = false;
  const controller = new AbortController();
  await service.stream(
    controller.signal,
    (event, data) => events.push({ event, data }),
    () => {
      opened = true;
    },
  );
  assert.equal(opened, true);
  assert.deepEqual(events, [
    { event: "snapshot", data: { runs: [] } },
    { event: "run", data: { run_id: "r1" } },
  ]);
});

test("ProgressController renews the lease only after a TUI render", async (t) => {
  const config = resolvePluginConfig(
    {
      clientId: "client-1",
      leaseTtlSeconds: 3,
      leaseIntervalMs: 15,
      renderFreshMs: 100,
      reconnectMs: 10,
    },
    { IPROGRESS_DATA_DIR: join(tmpdir(), "unused") },
    "linux",
  );
  const leases = [];
  let emit;
  let streamOpened = false;
  const service = {
    async stream(signal, onEvent, onOpen) {
      streamOpened = true;
      onOpen?.();
      emit = onEvent;
      onEvent("snapshot", { runs: [sampleRun("r1")], active_count: 1 });
      await new Promise((resolve) => signal.addEventListener("abort", resolve, { once: true }));
    },
    async postLease(request) {
      leases.push(request);
      return { ...request, expires_at: "soon" };
    },
  };
  const controller = new ProgressController(config, { service });
  t.after(() => controller.stop());
  const views = [];
  const unsubscribe = controller.subscribe((view) => views.push(view));
  controller.start();
  await delay(60);
  assert.equal(streamOpened, true);
  assert.equal(controller.view().activeCount, 1);
  assert.equal(controller.view().active[0].run_id, "r1");
  assert.equal(leases.length, 0, "lease must not be sent before the slot renders");

  controller.markRendered();
  await delay(50);
  assert.ok(leases.length >= 1, "lease should be sent once the slot renders");
  assert.equal(leases[0].host, "opencode");
  assert.equal(leases[0].client_id, "client-1");
  assert.equal(leases[0].ttl_seconds, 3);

  const beforeComplete = leases.length;
  emit("run", sampleRun("r1", { status: "completed", progress: { current: 4, total: 4 } }));
  await delay(60);
  assert.equal(controller.view().activeCount, 0);
  assert.equal(controller.view().lastFinished?.run_id, "r1");
  assert.equal(leases.length, beforeComplete, "lease must stop when no run is active");

  controller.stop();
  unsubscribe();
  await delay(20);
  assert.ok(views.length > 0);
});

test("ProgressController limits visible runs, sorts active runs and reconnects", async (t) => {
  const config = resolvePluginConfig(
    {
      clientId: "client-2",
      leaseIntervalMs: 20,
      renderFreshMs: 100,
      reconnectMs: 5,
    },
    { IPROGRESS_DATA_DIR: join(tmpdir(), "unused") },
    "linux",
  );
  const oldRun = sampleRun("old", { updated_at: "2026-01-01T00:00:00Z" });
  const newRun = sampleRun("new", { updated_at: "2026-01-01T00:01:00Z" });
  const thirdRun = sampleRun("third", { updated_at: "2026-01-01T00:00:30Z" });
  const fourthRun = sampleRun("fourth", { updated_at: "2026-01-01T00:00:10Z" });
  let calls = 0;
  let emit;
  const service = {
    async stream(signal, onEvent, onOpen) {
      calls += 1;
      if (calls === 1) throw new Error("service not ready");
      onOpen?.();
      emit = onEvent;
      onEvent("snapshot", { runs: [oldRun, newRun, thirdRun, fourthRun], active_count: 4 });
      await new Promise((resolve) => signal.addEventListener("abort", resolve, { once: true }));
    },
    async postLease() {
      throw new Error("not used");
    },
  };
  const controller = new ProgressController(config, { service });
  t.after(() => controller.stop());
  controller.start();
  await delay(80);
  assert.ok(calls >= 2, "controller should reconnect after a stream failure");
  const view = controller.view();
  assert.equal(view.connected, true);
  assert.equal(view.activeCount, 4);
  assert.deepEqual(
    view.active.map((run) => run.run_id),
    ["new", "third", "fourth"],
  );
  emit("removed", { run_id: "new" });
  assert.equal(controller.view().activeCount, 3);
  controller.stop();
});
