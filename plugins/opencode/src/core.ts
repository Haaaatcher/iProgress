/**
 * Core logic for the OpenCode iProgress host plugin.
 *
 * The plugin reads the local iProgress snapshot/SSE stream, keeps the latest
 * runs, and renews the UI lease only while the TUI slot is actually rendering
 * an active run. Keeping this module free of OpenTUI/Solid imports makes it
 * testable with Node's built-in test runner and reusable by other host parts.
 */

import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

export const DEFAULT_PORT = 43127;
export const DEFAULT_LEASE_HOST = "opencode";
export const DEFAULT_LEASE_TTL_SECONDS = 3;
export const DEFAULT_LEASE_INTERVAL_MS = 1000;
export const DEFAULT_RENDER_FRESH_MS = 1500;
export const DEFAULT_RECONNECT_MS = 800;
export const DEFAULT_REQUEST_TIMEOUT_MS = 2000;
export const MAX_VISIBLE_RUNS = 3;

export type RunStatus = "running" | "completed" | "failed";

export interface Progress {
  current: number;
  total?: number;
  unit?: string;
}

export interface RunSummary {
  run_id: string;
  title: string;
  status: RunStatus;
  started_at: string;
  updated_at: string;
  ended_at?: string;
  message: string;
  progress?: Progress;
  seq: number;
  event_count: number;
}

export interface LeaseInfo {
  host: string;
  client_id: string;
  expires_at: string;
}

export interface UiSnapshot {
  generated_at: string;
  runs: RunSummary[];
  active_count: number;
  lease?: LeaseInfo;
}

export interface PluginOptions {
  enabled?: boolean;
  url?: string;
  dataDir?: string;
  host?: string;
  clientId?: string;
  leaseTtlSeconds?: number;
  leaseIntervalMs?: number;
  renderFreshMs?: number;
  reconnectMs?: number;
  requestTimeoutMs?: number;
  maxVisibleRuns?: number;
  token?: string;
}

export interface PluginConfig {
  enabled: boolean;
  baseUrl: string;
  dataDir: string;
  host: string;
  clientId: string;
  leaseTtlSeconds: number;
  leaseIntervalMs: number;
  renderFreshMs: number;
  reconnectMs: number;
  requestTimeoutMs: number;
  maxVisibleRuns: number;
  token?: string;
}

export interface ProgressView {
  active: RunSummary[];
  activeCount: number;
  lastFinished: RunSummary | null;
  connected: boolean;
  hasSnapshot: boolean;
  now: number;
}

export interface SseEvent {
  event: string;
  data: string;
}

export interface LeaseRequest {
  host: string;
  client_id: string;
  ttl_seconds: number;
}

type Env = Record<string, string | undefined>;

function nonEmpty(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : undefined;
}

function parsePositiveInt(value: unknown, fallback: number, max: number): number {
  const parsed = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(parsed) || parsed <= 0) return fallback;
  return Math.min(Math.floor(parsed), max);
}

export function defaultDataDir(env: Env = process.env, platform: string = process.platform): string {
  if (env.IPROGRESS_DATA_DIR) return env.IPROGRESS_DATA_DIR;
  if (platform === "win32") {
    const local = env.LOCALAPPDATA || join(homedir(), "AppData", "Local");
    return join(local, "iProgress");
  }
  if (env.XDG_DATA_HOME) return join(env.XDG_DATA_HOME, "iprogress");
  if (env.HOME) return join(env.HOME, ".local", "share", "iprogress");
  return join(tmpdir(), "iprogress");
}

export function resolveBaseUrl(env: Env = process.env, override?: string): string {
  const explicit = nonEmpty(override) ?? nonEmpty(env.IPROGRESS_URL);
  if (explicit) return explicit.replace(/\/+$/, "");
  const port = parsePositiveInt(env.IPROGRESS_PORT, DEFAULT_PORT, 65535);
  return `http://127.0.0.1:${port}`;
}

export function resolvePluginConfig(
  options: PluginOptions = {},
  env: Env = process.env,
  platform: string = process.platform,
): PluginConfig {
  const dataDir = nonEmpty(options.dataDir) ?? defaultDataDir(env, platform);
  const clientId = nonEmpty(options.clientId) ?? `opencode-${process.pid}-${randomUUID().slice(0, 8)}`;
  return {
    enabled: options.enabled !== false,
    baseUrl: resolveBaseUrl(env, options.url),
    dataDir,
    host: nonEmpty(options.host) ?? DEFAULT_LEASE_HOST,
    clientId,
    leaseTtlSeconds: parsePositiveInt(
      options.leaseTtlSeconds ?? env.IPROGRESS_LEASE_TTL_SECONDS,
      DEFAULT_LEASE_TTL_SECONDS,
      10,
    ),
    leaseIntervalMs: parsePositiveInt(
      options.leaseIntervalMs ?? env.IPROGRESS_LEASE_INTERVAL_MS,
      DEFAULT_LEASE_INTERVAL_MS,
      60_000,
    ),
    renderFreshMs: parsePositiveInt(
      options.renderFreshMs ?? env.IPROGRESS_RENDER_FRESH_MS,
      DEFAULT_RENDER_FRESH_MS,
      60_000,
    ),
    reconnectMs: parsePositiveInt(
      options.reconnectMs ?? env.IPROGRESS_RECONNECT_MS,
      DEFAULT_RECONNECT_MS,
      60_000,
    ),
    requestTimeoutMs: parsePositiveInt(
      options.requestTimeoutMs ?? env.IPROGRESS_REQUEST_TIMEOUT_MS,
      DEFAULT_REQUEST_TIMEOUT_MS,
      60_000,
    ),
    maxVisibleRuns: parsePositiveInt(
      options.maxVisibleRuns ?? env.IPROGRESS_MAX_VISIBLE_RUNS,
      MAX_VISIBLE_RUNS,
      10,
    ),
    token: nonEmpty(options.token) ?? nonEmpty(env.IPROGRESS_TOKEN),
  };
}

export function readToken(config: Pick<PluginConfig, "dataDir" | "token">): string | undefined {
  if (config.token) return config.token;
  try {
    return nonEmpty(readFileSync(join(config.dataDir, "token"), "utf8"));
  } catch {
    return undefined;
  }
}

// ---------------------------------------------------------------------------
// SSE parser
// ---------------------------------------------------------------------------

export class SseParser {
  private buffer = "";
  private eventName = "";
  private dataLines: string[] = [];

  push(chunk: string): SseEvent[] {
    this.buffer += chunk;
    const events: SseEvent[] = [];
    let newline = this.buffer.indexOf("\n");
    while (newline >= 0) {
      let line = this.buffer.slice(0, newline);
      this.buffer = this.buffer.slice(newline + 1);
      if (line.endsWith("\r")) line = line.slice(0, -1);
      this.processLine(line, events);
      newline = this.buffer.indexOf("\n");
    }
    return events;
  }

  end(): SseEvent[] {
    const events: SseEvent[] = [];
    if (this.buffer.length > 0) {
      let line = this.buffer;
      if (line.endsWith("\r")) line = line.slice(0, -1);
      this.buffer = "";
      this.processLine(line, events);
    }
    this.flush(events);
    return events;
  }

  private processLine(line: string, events: SseEvent[]): void {
    if (line === "") {
      this.flush(events);
      return;
    }
    if (line.startsWith(":")) return;
    const colon = line.indexOf(":");
    const field = colon >= 0 ? line.slice(0, colon) : line;
    let value = colon >= 0 ? line.slice(colon + 1) : "";
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "event") {
      this.eventName = value;
    } else if (field === "data") {
      this.dataLines.push(value);
    }
  }

  private flush(events: SseEvent[]): void {
    if (this.dataLines.length > 0) {
      events.push({
        event: this.eventName || "message",
        data: this.dataLines.join("\n"),
      });
    }
    this.eventName = "";
    this.dataLines = [];
  }
}

// ---------------------------------------------------------------------------
// HTTP service client
// ---------------------------------------------------------------------------

export class NoTokenError extends Error {
  constructor() {
    super("iProgress bearer token is not available yet");
    this.name = "NoTokenError";
  }
}

export class HttpError extends Error {
  status: number;
  code?: string;

  constructor(status: number, message: string, code?: string) {
    super(message);
    this.name = "HttpError";
    this.status = status;
    this.code = code;
  }
}

function linkAbort(external: AbortSignal | undefined): {
  controller: AbortController;
  detach: () => void;
} {
  const controller = new AbortController();
  if (!external) return { controller, detach: () => {} };
  if (external.aborted) {
    controller.abort(external.reason);
    return { controller, detach: () => {} };
  }
  const onAbort = () => controller.abort(external.reason);
  external.addEventListener("abort", onAbort, { once: true });
  return {
    controller,
    detach: () => external.removeEventListener("abort", onAbort),
  };
}

async function responseError(response: Response): Promise<HttpError> {
  let message = `iProgress request failed with ${response.status}`;
  let code: string | undefined;
  try {
    const text = await response.text();
    if (text) {
      try {
        const body = JSON.parse(text) as { error?: unknown; code?: unknown };
        if (typeof body.error === "string" && body.error) message = body.error;
        if (typeof body.code === "string") code = body.code;
      } catch {
        message = text.slice(0, 500);
      }
    }
  } catch {
    // Keep the status-based message.
  }
  return new HttpError(response.status, message, code);
}

export class IProgressService {
  private readonly config: PluginConfig;
  private readonly fetchImpl: typeof fetch;

  constructor(config: PluginConfig, fetchImpl: typeof fetch = globalThis.fetch) {
    this.config = config;
    this.fetchImpl = fetchImpl;
  }

  private token(): string {
    const token = readToken(this.config);
    if (!token) throw new NoTokenError();
    return token;
  }

  async snapshot(signal?: AbortSignal): Promise<UiSnapshot> {
    const token = this.token();
    const { controller, detach } = linkAbort(signal);
    const timer = setTimeout(() => controller.abort(new Error("request timeout")), this.config.requestTimeoutMs);
    try {
      const response = await this.fetchImpl(`${this.config.baseUrl}/v1/ui-snapshot`, {
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "application/json",
        },
        signal: controller.signal,
      });
      if (!response.ok) throw await responseError(response);
      return (await response.json()) as UiSnapshot;
    } finally {
      clearTimeout(timer);
      detach();
    }
  }

  async postLease(request: LeaseRequest, signal?: AbortSignal): Promise<LeaseInfo> {
    const token = this.token();
    const { controller, detach } = linkAbort(signal);
    const timer = setTimeout(() => controller.abort(new Error("request timeout")), this.config.requestTimeoutMs);
    try {
      const response = await this.fetchImpl(`${this.config.baseUrl}/v1/ui-clients/lease`, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "application/json",
          "Content-Type": "application/json",
        },
        body: JSON.stringify(request),
        signal: controller.signal,
      });
      if (!response.ok) throw await responseError(response);
      const body = (await response.json()) as { lease: LeaseInfo };
      return body.lease;
    } finally {
      clearTimeout(timer);
      detach();
    }
  }

  async stream(
    signal: AbortSignal,
    onEvent: (event: string, data: unknown) => void,
    onOpen?: () => void,
  ): Promise<void> {
    const token = this.token();
    const { controller, detach } = linkAbort(signal);
    let timer: ReturnType<typeof setTimeout> | undefined = setTimeout(
      () => controller.abort(new Error("request timeout")),
      this.config.requestTimeoutMs,
    );
    try {
      const response = await this.fetchImpl(`${this.config.baseUrl}/v1/stream`, {
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "text/event-stream",
        },
        signal: controller.signal,
      });
      if (timer) {
        clearTimeout(timer);
        timer = undefined;
      }
      if (!response.ok) throw await responseError(response);
      if (!response.body) throw new Error("iProgress stream response has no body");
      onOpen?.();

      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      const parser = new SseParser();
      const dispatch = (events: SseEvent[]) => {
        for (const item of events) {
          if (!item.data) continue;
          let data: unknown;
          try {
            data = JSON.parse(item.data);
          } catch {
            continue;
          }
          onEvent(item.event, data);
        }
      };
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          dispatch(parser.push(decoder.decode(value, { stream: true })));
        }
        dispatch(parser.push(decoder.decode()));
        dispatch(parser.end());
      } finally {
        reader.releaseLock();
      }
    } finally {
      if (timer) clearTimeout(timer);
      detach();
    }
  }
}

// ---------------------------------------------------------------------------
// Progress state + controller
// ---------------------------------------------------------------------------

function timestamp(value: string | undefined): number {
  if (!value) return 0;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : 0;
}

export function isRunSummary(value: unknown): value is RunSummary {
  if (!value || typeof value !== "object") return false;
  const run = value as Partial<RunSummary>;
  return typeof run.run_id === "string" && typeof run.status === "string";
}

export interface ControllerHooks {
  fetchImpl?: typeof fetch;
  now?: () => number;
  service?: IProgressService;
  setIntervalImpl?: typeof setInterval;
  clearIntervalImpl?: typeof clearInterval;
  sleep?: (ms: number, signal: AbortSignal) => Promise<void>;
}

export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal?.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(done, ms);
    function done() {
      cleanup();
      resolve();
    }
    function onAbort() {
      clearTimeout(timer);
      cleanup();
      resolve();
    }
    function cleanup() {
      signal?.removeEventListener("abort", onAbort);
    }
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

export class ProgressController {
  readonly config: PluginConfig;
  private readonly service: IProgressService;
  private readonly now: () => number;
  private readonly sleepImpl: (ms: number, signal: AbortSignal) => Promise<void>;
  private readonly setIntervalImpl: typeof setInterval;
  private readonly clearIntervalImpl: typeof clearInterval;
  private readonly runs = new Map<string, RunSummary>();
  private readonly listeners = new Set<(view: ProgressView) => void>();
  private connected = false;
  private hasSnapshot = false;
  private lastRenderedAt: number | null = null;
  private abort = new AbortController();
  private timer: ReturnType<typeof setInterval> | undefined;
  private started = false;
  private stopped = false;
  private leaseInFlight = false;

  constructor(config: PluginConfig, hooks: ControllerHooks = {}) {
    this.config = config;
    this.now = hooks.now ?? (() => Date.now());
    this.service = hooks.service ?? new IProgressService(config, hooks.fetchImpl ?? globalThis.fetch);
    this.setIntervalImpl = hooks.setIntervalImpl ?? setInterval;
    this.clearIntervalImpl = hooks.clearIntervalImpl ?? clearInterval;
    this.sleepImpl = hooks.sleep ?? sleep;
  }

  start(): void {
    if (!this.config.enabled || this.started || this.stopped) return;
    this.started = true;
    this.timer = this.setIntervalImpl(() => this.tick(), this.config.leaseIntervalMs);
    void this.runStream();
  }

  stop(): void {
    if (this.stopped) return;
    this.stopped = true;
    if (this.timer !== undefined) {
      this.clearIntervalImpl(this.timer);
      this.timer = undefined;
    }
    this.abort.abort();
  }

  subscribe(listener: (view: ProgressView) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Called by the TUI slot render path only while active progress is drawn. */
  markRendered(): void {
    if (!this.stopped) this.lastRenderedAt = this.now();
  }

  view(): ProgressView {
    const runs = [...this.runs.values()];
    const active = runs
      .filter((run) => run.status === "running")
      .sort((a, b) => timestamp(b.updated_at) - timestamp(a.updated_at));
    const finished = runs
      .filter((run) => run.status !== "running")
      .sort(
        (a, b) =>
          timestamp(b.ended_at ?? b.updated_at) - timestamp(a.ended_at ?? a.updated_at),
      );
    return {
      active: active.slice(0, this.config.maxVisibleRuns),
      activeCount: active.length,
      lastFinished: finished[0] ?? null,
      connected: this.connected,
      hasSnapshot: this.hasSnapshot,
      now: this.now(),
    };
  }

  private emit(): void {
    if (this.listeners.size === 0) return;
    const view = this.view();
    for (const listener of this.listeners) listener(view);
  }

  private setConnected(connected: boolean): void {
    if (this.connected === connected) return;
    this.connected = connected;
    this.emit();
  }

  private applySnapshot(data: unknown): void {
    if (!data || typeof data !== "object") return;
    const snapshot = data as Partial<UiSnapshot>;
    if (!Array.isArray(snapshot.runs)) return;
    this.runs.clear();
    for (const run of snapshot.runs) {
      if (isRunSummary(run)) this.runs.set(run.run_id, run);
    }
    this.hasSnapshot = true;
    this.emit();
  }

  private applyRun(data: unknown): void {
    if (!isRunSummary(data)) return;
    this.runs.set(data.run_id, data);
    this.hasSnapshot = true;
    this.emit();
  }

  private applyRemoved(data: unknown): void {
    if (!data || typeof data !== "object") return;
    const runId = (data as { run_id?: unknown }).run_id;
    if (typeof runId !== "string") return;
    if (this.runs.delete(runId)) this.emit();
  }

  private handleEvent(event: string, data: unknown): void {
    if (event === "snapshot") this.applySnapshot(data);
    else if (event === "run") this.applyRun(data);
    else if (event === "removed") this.applyRemoved(data);
  }

  private async runStream(): Promise<void> {
    while (!this.stopped) {
      try {
        await this.service.stream(
          this.abort.signal,
          (event, data) => this.handleEvent(event, data),
          () => this.setConnected(true),
        );
      } catch {
        // Missing token, daemon restart, or network error: reconnect below.
      }
      if (this.stopped) return;
      this.setConnected(false);
      await this.sleepImpl(this.config.reconnectMs, this.abort.signal);
    }
  }

  private tick(): void {
    if (this.stopped) return;
    const hasActive = [...this.runs.values()].some((run) => run.status === "running");
    if (!hasActive) return;
    this.emit();
    const now = this.now();
    const renderedRecently =
      this.lastRenderedAt !== null && now - this.lastRenderedAt <= this.config.renderFreshMs;
    if (renderedRecently) void this.renewLease();
  }

  private async renewLease(): Promise<void> {
    if (this.leaseInFlight || this.stopped) return;
    this.leaseInFlight = true;
    try {
      await this.service.postLease(
        {
          host: this.config.host,
          client_id: this.config.clientId,
          ttl_seconds: this.config.leaseTtlSeconds,
        },
        this.abort.signal,
      );
    } catch {
      // Lease failures are non-fatal; the standalone viewer will return.
    } finally {
      this.leaseInFlight = false;
    }
  }
}

// ---------------------------------------------------------------------------
// Formatting helpers shared by the TUI slot renderers
// ---------------------------------------------------------------------------

export function singleLine(text: string | undefined): string {
  return (text ?? "").split(/\s+/).filter(Boolean).join(" ");
}

/** Truncates by approximate display width: ASCII = 1, wide/CJK = 2. */
export function truncate(text: string, maxUnits: number): string {
  if (maxUnits <= 0) return "";
  let out = "";
  let units = 0;
  let truncated = false;
  for (const ch of text) {
    const width = ch.charCodeAt(0) < 128 ? 1 : 2;
    if (units + width > maxUnits) {
      truncated = true;
      break;
    }
    out += ch;
    units += width;
  }
  if (!truncated) return out;
  while (out.endsWith(" ")) out = out.slice(0, -1);
  return `${out}…`;
}

export function progressFraction(progress: Progress | undefined): number | null {
  if (!progress || typeof progress.total !== "number" || progress.total <= 0) return null;
  const fraction = progress.current / progress.total;
  if (!Number.isFinite(fraction)) return null;
  return Math.min(1, Math.max(0, fraction));
}

export function percentLabel(progress: Progress | undefined): string {
  const fraction = progressFraction(progress);
  return fraction === null ? "Working" : `${Math.round(fraction * 100)}%`;
}

export function formatCount(progress: Progress | undefined): string {
  if (!progress) return "Starting…";
  const unit = progress.unit?.trim();
  if (typeof progress.total === "number" && progress.total > 0) {
    return unit
      ? `${progress.current} / ${progress.total} ${unit}`
      : `${progress.current} / ${progress.total}`;
  }
  if (progress.current > 0) {
    return `${progress.current} ${unit || "steps"} processed`;
  }
  return "Working…";
}

export function progressBar(
  progress: Progress | undefined,
  width: number,
  now: number,
): string {
  const size = Math.max(4, Math.floor(width));
  const fraction = progressFraction(progress);
  if (fraction !== null) {
    const filled = Math.min(size, Math.round(fraction * size));
    return `${"█".repeat(filled)}${"░".repeat(size - filled)}`;
  }
  const phase = ((now / 1000) * 0.85) % 2;
  const position = phase <= 1 ? phase : 2 - phase;
  const eased = position * position * (3 - 2 * position);
  const segment = Math.max(1, Math.round(size * 0.36));
  const start = Math.round((size - segment) * eased);
  return `${"░".repeat(start)}${"█".repeat(segment)}${"░".repeat(size - start - segment)}`;
}

export function formatElapsed(startedAt: string | undefined, now: number): string {
  const started = timestamp(startedAt);
  if (!started) return "0s";
  const seconds = Math.max(0, Math.floor((now - started) / 1000));
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, "0")}s`;
  return `${Math.floor(seconds / 3600)}h ${String(Math.floor((seconds % 3600) / 60)).padStart(2, "0")}m`;
}
