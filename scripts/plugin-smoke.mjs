import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { ProgressController, resolvePluginConfig } from "../plugins/opencode/dist/core.js";

const env = process.env;
const config = resolvePluginConfig(
  {
    leaseIntervalMs: 100,
    renderFreshMs: 600,
    reconnectMs: 100,
    requestTimeoutMs: 2000,
  },
  env,
);
const token = readFileSync(join(config.dataDir, "token"), "utf8").trim();
const baseUrl = config.baseUrl;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitFor(description, predicate, timeoutMs = 5000) {
  const deadline = Date.now() + timeoutMs;
  let lastError;
  while (Date.now() < deadline) {
    try {
      const value = await predicate();
      if (value) return value;
    } catch (error) {
      lastError = error;
    }
    await sleep(50);
  }
  throw new Error(`timed out waiting for ${description}${lastError ? `: ${lastError.message}` : ""}`);
}

async function getSnapshot() {
  const response = await fetch(`${baseUrl}/v1/ui-snapshot`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  assert.equal(response.status, 200, "ui-snapshot should return 200");
  return response.json();
}

async function postEvent(event) {
  const response = await fetch(`${baseUrl}/v1/events`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${token}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify(event),
  });
  assert.ok(response.ok, `post event ${event.type} failed with ${response.status}`);
}

let leaseRequests = 0;
const fetchImpl = async (url, init) => {
  if (String(url).includes("/v1/ui-clients/lease")) leaseRequests += 1;
  return fetch(url, init);
};

const controller = new ProgressController(config, { fetchImpl });
let view;
controller.subscribe((next) => {
  view = next;
});
controller.start();

try {
  await waitFor("initial SSE snapshot", () => view?.connected && view?.hasSnapshot);

  const runId = `plugin-smoke-${Date.now()}`;
  const timestamp = new Date().toISOString();
  await postEvent({
    version: 1,
    event_id: `${runId}-start`,
    run_id: runId,
    type: "run.started",
    timestamp,
    message: "OpenCode plugin smoke run",
    progress: { current: 0, total: 4, unit: "steps" },
  });
  await postEvent({
    version: 1,
    event_id: `${runId}-progress`,
    run_id: runId,
    type: "progress.updated",
    timestamp: new Date().toISOString(),
    message: "Halfway through the plugin smoke run",
    progress: { current: 2, total: 4, unit: "steps" },
  });

  const activeRun = await waitFor(
    "active run with progress in plugin view",
    () => view?.active.find((run) => run.run_id === runId && run.progress?.current === 2),
  );
  assert.equal(activeRun.progress.current, 2);

  // The plugin must not take the display from the standalone viewer until a
  // TUI slot actually renders progress.
  await sleep(350);
  const beforeRender = await getSnapshot();
  assert.equal(beforeRender.lease, undefined, "lease was sent before the slot rendered");
  assert.equal(leaseRequests, 0, "no lease request should be sent before render");

  controller.markRendered();
  const lease = await waitFor("UI lease renewal", async () => {
    const snapshot = await getSnapshot();
    return snapshot.lease?.host === "opencode" ? snapshot.lease : undefined;
  });
  assert.equal(lease.host, "opencode");
  assert.ok(lease.client_id.startsWith("opencode-"), `unexpected client_id: ${lease.client_id}`);
  assert.ok(leaseRequests >= 1, "lease request was not sent");

  await postEvent({
    version: 1,
    event_id: `${runId}-done`,
    run_id: runId,
    type: "run.completed",
    timestamp: new Date().toISOString(),
    message: "OpenCode plugin smoke run complete",
    progress: { current: 4, total: 4, unit: "steps" },
  });
  await waitFor("run completion in plugin view", () => view?.activeCount === 0);
  const requestsAfterCompletion = leaseRequests;
  await sleep(350);
  assert.equal(
    leaseRequests,
    requestsAfterCompletion,
    "lease requests continued after all runs finished",
  );

  controller.stop();
  await waitFor(
    "lease expiry after plugin stop",
    async () => {
      const snapshot = await getSnapshot();
      return snapshot.lease === undefined;
    },
    6000,
  );
  console.log("OpenCode plugin core stream, render-gated lease and lease expiry verified");
} finally {
  controller.stop();
}
