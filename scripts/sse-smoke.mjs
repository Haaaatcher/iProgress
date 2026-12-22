#!/usr/bin/env node
/** Verifies the SSE stream used by the viewer and future host plugins. */
import { readFileSync } from "node:fs";
import { join } from "node:path";

const dataDir = process.env.IPROGRESS_DATA_DIR;
if (!dataDir) throw new Error("IPROGRESS_DATA_DIR is required");
const port = process.env.IPROGRESS_PORT ?? "43127";
const base = `http://127.0.0.1:${port}`;
const token = readFileSync(join(dataDir, "token"), "utf8").trim();
const headers = { authorization: `Bearer ${token}`, "content-type": "application/json" };
const runId = `sse-smoke-${Date.now()}`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const controller = new AbortController();
const timer = setTimeout(() => controller.abort(), 15000);
const seen = [];
try {
  const stream = await fetch(`${base}/v1/stream`, {
    headers: { authorization: `Bearer ${token}`, accept: "text/event-stream" },
    signal: controller.signal,
  });
  if (!stream.ok) throw new Error(`stream returned ${stream.status}`);
  const reader = stream.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let eventName = "";
  let data = "";
  const consume = async () => {
    while (true) {
      const { value, done } = await reader.read();
      if (done) return;
      buffer += decoder.decode(value, { stream: true });
      let index;
      while ((index = buffer.indexOf("\n")) >= 0) {
        const line = buffer.slice(0, index).replace(/\r$/, "");
        buffer = buffer.slice(index + 1);
        if (line === "") {
          if (eventName && data) {
            const payload = JSON.parse(data);
            seen.push({ event: eventName, data: payload });
            if (eventName === "snapshot") {
              // Trigger a run only after the initial snapshot proves the
              // subscription is live.
              await fetch(`${base}/v1/events`, {
                method: "POST",
                headers,
                body: JSON.stringify({
                  version: 1,
                  event_id: `${runId}-start`,
                  run_id: runId,
                  type: "run.started",
                  timestamp: new Date().toISOString(),
                  message: "SSE smoke run",
                  progress: { current: 0, total: 3, unit: "steps" },
                }),
              });
            }
            if (eventName === "run" && payload.run_id === runId) {
              await fetch(`${base}/v1/events`, {
                method: "POST",
                headers,
                body: JSON.stringify({
                  version: 1,
                  event_id: `${runId}-done`,
                  run_id: runId,
                  type: "run.completed",
                  timestamp: new Date().toISOString(),
                  message: "SSE smoke run complete",
                  progress: { current: 3, total: 3, unit: "steps" },
                }),
              });
              return;
            }
          }
          eventName = "";
          data = "";
        } else if (line.startsWith("event:")) {
          eventName = line.slice(6).trim();
        } else if (line.startsWith("data:")) {
          data += line.slice(5).trim();
        }
      }
    }
  };
  await Promise.race([consume(), sleep(10000).then(() => { throw new Error("SSE timeout"); })]);
  const snapshot = seen.find((entry) => entry.event === "snapshot");
  const run = seen.find((entry) => entry.event === "run" && entry.data.run_id === runId);
  if (!snapshot) throw new Error("no snapshot event");
  if (!run) throw new Error("no run event");
  if (run.data.progress.total !== 3) throw new Error("run event lost progress");
  console.log("SSE smoke test passed:", snapshot.event, run.data.title, run.data.progress);
} finally {
  clearTimeout(timer);
  controller.abort();
}
