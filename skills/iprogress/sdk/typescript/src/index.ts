/**
 * iProgress TypeScript SDK (Node.js 22+).
 *
 * Events are buffered in a bounded queue and delivered in the background with
 * at most three retries. A missing or unavailable service never throws into the
 * caller: events are dropped with a warning after the SDK gives up.
 */

import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export const EVENT_VERSION = 1 as const;
export const DEFAULT_PORT = 43127;
export const MAX_QUEUE = 256;
export const MAX_RETRIES = 3;
export const MAX_MESSAGE_CHARS = 4096;

export type EventType =
  | "run.started"
  | "progress.updated"
  | "log"
  | "run.completed"
  | "run.failed";

export type RunStatus = "running" | "completed" | "failed";

export interface Progress {
  current: number;
  total?: number;
  unit?: string;
}

export interface ProgressEvent {
  version: typeof EVENT_VERSION;
  event_id: string;
  run_id: string;
  type: EventType;
  timestamp: string;
  message: string;
  progress?: Progress;
  data?: Record<string, unknown>;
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

export interface ClientOptions {
  /** Defaults to IPROGRESS_URL, then http://127.0.0.1:43127. */
  baseUrl?: string;
  /** Defaults to IPROGRESS_TOKEN, then <dataDir>/token. */
  token?: string;
  dataDir?: string;
  /** Set false to disable all reporting. */
  enabled?: boolean;
  /** Replacement for console.warn, for example a logger. */
  warn?: (message: string) => void;
  /** Injectable fetch implementation, mainly for tests. */
  fetchImpl?: typeof fetch;
  /** Per-attempt request timeout. Defaults to 2000 ms. */
  requestTimeoutMs?: number;
}

export interface RunOptions {
  /** Shown as the viewer title. Required. */
  title: string;
  /** Defaults to a random UUID. */
  runId?: string;
  /** Omit for an indeterminate progress bar. */
  total?: number;
  unit?: string;
  current?: number;
  metadata?: Record<string, unknown>;
}

type SendResult = "ok" | "retry" | "drop";

interface QueueItem {
  event: ProgressEvent;
}

function nowIso(): string {
  return new Date().toISOString();
}

function charLength(text: string): number {
  return [...text].length;
}

function hasControlChars(text: string): boolean {
  return /[\u0000-\u001f\u007f-\u009f]/.test(text);
}

function clampMessage(message: string): string {
  if (charLength(message) <= MAX_MESSAGE_CHARS) return message;
  return [...message].slice(0, MAX_MESSAGE_CHARS).join("");
}

function resolveDataDir(explicit?: string): string {
  if (explicit) return explicit;
  if (process.env.IPROGRESS_DATA_DIR) return process.env.IPROGRESS_DATA_DIR;
  if (process.platform === "win32") {
    return join(process.env.LOCALAPPDATA ?? homedir(), "iProgress");
  }
  if (process.env.XDG_DATA_HOME) {
    return join(process.env.XDG_DATA_HOME, "iprogress");
  }
  return join(homedir(), ".local", "share", "iprogress");
}

function resolveBaseUrl(explicit?: string): string {
  const candidate = explicit ?? process.env.IPROGRESS_URL;
  if (candidate && candidate.trim()) return candidate.trim().replace(/\/+$/, "");
  const port = Number(process.env.IPROGRESS_PORT ?? DEFAULT_PORT);
  return `http://127.0.0.1:${Number.isFinite(port) && port > 0 ? port : DEFAULT_PORT}`;
}

function validateProgress(current: number, total?: number): void {
  if (!Number.isInteger(current) || current < 0) {
    throw new RangeError("progress.current must be a non-negative integer");
  }
  if (total !== undefined) {
    if (!Number.isInteger(total) || total <= 0) {
      throw new RangeError("progress.total must be a positive integer");
    }
    if (current > total) {
      throw new RangeError("progress.current must not exceed progress.total");
    }
  }
}

/**
 * Validates one event against the version 1 contract. Returns a list of human
 * readable problems; an empty list means the event is valid.
 */
export function validateEvent(value: unknown): string[] {
  const problems: string[] = [];
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return ["event must be an object"];
  }
  const event = value as Record<string, unknown>;
  if (event.version !== EVENT_VERSION) {
    problems.push(`version must be ${EVENT_VERSION}`);
  }
  for (const field of ["event_id", "run_id"]) {
    const text = event[field];
    if (typeof text !== "string" || text.length === 0 || charLength(text) > 200) {
      problems.push(`${field} must be a non-empty string of at most 200 characters`);
    } else if (hasControlChars(text)) {
      problems.push(`${field} must not contain control characters`);
    }
  }
  const types: EventType[] = [
    "run.started",
    "progress.updated",
    "log",
    "run.completed",
    "run.failed",
  ];
  if (!types.includes(event.type as EventType)) {
    problems.push("type is not a known event type");
  }
  if (typeof event.timestamp !== "string" || Number.isNaN(Date.parse(event.timestamp))) {
    problems.push("timestamp must be an RFC 3339 string");
  }
  if (typeof event.message !== "string") {
    problems.push("message must be a string");
  } else if (charLength(event.message) > MAX_MESSAGE_CHARS) {
    problems.push(`message must be at most ${MAX_MESSAGE_CHARS} characters`);
  }
  if (event.progress !== undefined) {
    const progress = event.progress;
    if (typeof progress !== "object" || progress === null || Array.isArray(progress)) {
      problems.push("progress must be an object when present");
    } else {
      const value = progress as Record<string, unknown>;
      const current = value.current ?? 0;
      const total = value.total;
      if (typeof current !== "number" || !Number.isInteger(current) || current < 0) {
        problems.push("progress.current must be a non-negative integer");
      }
      if (total !== undefined) {
        if (typeof total !== "number" || !Number.isInteger(total) || total <= 0) {
          problems.push("progress.total must be a positive integer when present");
        } else if (
          typeof current === "number" &&
          Number.isInteger(current) &&
          current > total
        ) {
          problems.push("progress.current must not exceed progress.total");
        }
      }
      if (value.unit !== undefined && typeof value.unit !== "string") {
        problems.push("progress.unit must be a string when present");
      }
    }
  }
  if (
    event.data !== undefined &&
    (typeof event.data !== "object" || event.data === null || Array.isArray(event.data))
  ) {
    problems.push("data must be an object when present");
  }
  return problems;
}

/**
 * One progress reporter. Events are queued immediately; they are delivered in
 * the background and preserve order.
 */
export class ProgressClient {
  readonly baseUrl: string;
  readonly dataDir: string;
  private readonly explicitToken?: string;
  private readonly enabled: boolean;
  private readonly warn: (message: string) => void;
  private readonly fetchImpl: typeof fetch;
  private readonly requestTimeoutMs: number;
  private readonly queue: QueueItem[] = [];
  private readonly waiters: Array<() => void> = [];
  private readonly lastWarnAt = new Map<string, number>();
  private tokenCache?: { value: string; at: number };
  private timer: ReturnType<typeof setTimeout> | null = null;
  private flushing = false;
  private dropped = 0;

  constructor(options: ClientOptions = {}) {
    this.baseUrl = resolveBaseUrl(options.baseUrl);
    this.dataDir = resolveDataDir(options.dataDir);
    this.explicitToken = options.token ?? process.env.IPROGRESS_TOKEN;
    this.enabled = options.enabled ?? true;
    this.warn = options.warn ?? ((message) => console.warn(`[iprogress] ${message}`));
    this.fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
    this.requestTimeoutMs = options.requestTimeoutMs ?? 2000;
  }

  get queued(): number {
    return this.queue.length;
  }

  get droppedCount(): number {
    return this.dropped;
  }

  start(options: RunOptions): ProgressRun {
    const runId = options.runId ?? randomUUID();
    if (!runId || charLength(runId) > 200 || hasControlChars(runId)) {
      throw new RangeError("runId must be a non-empty string of at most 200 characters");
    }
    const trimmedTitle = options.title.trim();
    if (!trimmedTitle) throw new RangeError("title must not be empty");
    const title = clampMessage(trimmedTitle);
    const current = options.current ?? 0;
    if (options.total !== undefined) validateProgress(current, options.total);
    const progress: Progress | undefined =
      options.total !== undefined
        ? { current, total: options.total, ...(options.unit ? { unit: options.unit } : {}) }
        : undefined;
    const event: ProgressEvent = {
      version: EVENT_VERSION,
      event_id: randomUUID(),
      run_id: runId,
      type: "run.started",
      timestamp: nowIso(),
      message: title,
      ...(progress ? { progress } : {}),
      ...(options.metadata ? { data: { metadata: options.metadata } } : {}),
    };
    const run = new ProgressRun(this, runId, title, options.total, options.unit, current);
    this.enqueue(event);
    return run;
  }

  /** Waits until the queue drains, or until the timeout expires. */
  async flush(timeoutMs = 5000): Promise<boolean> {
    this.schedule();
    if (this.idle()) return true;
    return new Promise<boolean>((resolve) => {
      let settled = false;
      const finish = (value: boolean) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve(value);
      };
      const timer = setTimeout(() => finish(false), Math.max(0, timeoutMs));
      this.waiters.push(() => finish(true));
    });
  }

  /** Applies a single event from a run and returns immediately. */
  enqueue(event: ProgressEvent): void {
    if (!this.enabled) return;
    if (this.queue.length >= MAX_QUEUE) {
      // Never evict run.started or a terminal event: the service rejects runs
      // without their start marker and the final state would be lost. Drop the
      // oldest intermediate event instead; if none exists, drop the new event.
      const index = this.queue.findIndex(
        (item) => item.event.type === "progress.updated" || item.event.type === "log",
      );
      if (index < 0) {
        this.dropped += 1;
        this.warnThrottled(
          "queue-full",
          `queue full (${MAX_QUEUE}); dropped new ${event.type} for ${event.run_id}`,
        );
        return;
      }
      const removed = this.queue.splice(index, 1)[0];
      this.dropped += 1;
      this.warnThrottled(
        "queue-full",
        `queue full (${MAX_QUEUE}); dropped ${removed?.event.type ?? "event"} for ${
          removed?.event.run_id ?? "unknown run"
        }`,
      );
    }
    this.queue.push({ event });
    this.schedule();
  }

  private idle(): boolean {
    return this.queue.length === 0 && !this.flushing;
  }

  private schedule(): void {
    if (this.timer !== null || this.flushing || this.queue.length === 0) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.pump();
    }, 0);
    this.timer.unref?.();
  }

  private settle(): void {
    if (!this.idle()) return;
    const waiters = this.waiters.splice(0);
    for (const waiter of waiters) waiter();
  }

  private async pump(): Promise<void> {
    if (this.flushing) return;
    this.flushing = true;
    try {
      while (this.queue.length > 0) {
        // Remove the event before awaiting delivery. Keeping it at the head
        // while in flight lets the queue-full eviction below splice it out,
        // and the trailing shift would then discard the next event unsent.
        const item = this.queue.shift();
        if (!item) break;
        await this.deliver(item.event);
        this.settle();
      }
    } finally {
      this.flushing = false;
    }
    this.settle();
    if (this.queue.length > 0) this.schedule();
  }

  private async deliver(event: ProgressEvent): Promise<void> {
    for (let attempt = 0; attempt <= MAX_RETRIES; attempt += 1) {
      let result: SendResult;
      try {
        result = await this.send(event);
      } catch (error) {
        result = "retry";
        this.warnThrottled(
          `network:${event.run_id}`,
          `cannot reach iprogressd at ${this.baseUrl}: ${
            error instanceof Error ? error.message : String(error)
          }`,
        );
      }
      if (result === "ok" || result === "drop") return;
      if (attempt < MAX_RETRIES) {
        await sleep([100, 300, 700][attempt] ?? 700);
      }
    }
    this.warnThrottled(
      `exhausted:${event.run_id}`,
      `dropped ${event.type} for run ${event.run_id} after ${MAX_RETRIES} retries`,
    );
  }

  private async send(event: ProgressEvent): Promise<SendResult> {
    const token = this.token();
    if (!token) {
      this.warnThrottled(
        "no-token",
        "bearer token not found; start iprogressd once to create it",
      );
      return "retry";
    }
    const response = await this.fetchImpl(`${this.baseUrl}/v1/events`, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: `Bearer ${token}`,
      },
      body: JSON.stringify(event),
      signal: AbortSignal.timeout(this.requestTimeoutMs),
    });
    // Consume the body so connections are reusable and errors are visible.
    await response.text().catch(() => undefined);
    if (response.ok) return "ok";
    if (response.status === 401) {
      this.tokenCache = undefined;
      return "retry";
    }
    if (response.status === 429 || response.status >= 500) return "retry";
    if (response.status === 409) return "drop";
    this.warnThrottled(
      `http:${response.status}:${event.run_id}`,
      `event ${event.event_id} rejected with HTTP ${response.status}`,
    );
    return "drop";
  }

  private token(): string | undefined {
    if (this.explicitToken) return this.explicitToken;
    if (this.tokenCache && Date.now() - this.tokenCache.at < 2000) {
      return this.tokenCache.value || undefined;
    }
    try {
      const value = readFileSync(join(this.dataDir, "token"), "utf8").trim();
      this.tokenCache = { value, at: Date.now() };
      return value || undefined;
    } catch {
      this.tokenCache = { value: "", at: Date.now() };
      return undefined;
    }
  }

  private warnThrottled(key: string, message: string): void {
    const now = Date.now();
    const last = this.lastWarnAt.get(key) ?? 0;
    if (now - last < 30_000) return;
    this.lastWarnAt.set(key, now);
    this.warn(message);
  }
}

/** A single run created by `ProgressClient.start` or `ProgressRun.start`. */
export class ProgressRun {
  readonly id: string;
  readonly title: string;
  private readonly client: ProgressClient;
  private lastTotal?: number;
  private lastUnit?: string;
  private lastCurrent: number;
  private finished = false;

  /** @internal Use `ProgressClient.start` or `ProgressRun.start`. */
  constructor(
    client: ProgressClient,
    id: string,
    title: string,
    total: number | undefined,
    unit: string | undefined,
    current: number,
  ) {
    this.client = client;
    this.id = id;
    this.title = title;
    this.lastTotal = total;
    this.lastUnit = unit;
    this.lastCurrent = current;
  }

  /** Reports progress. Omit `total` for an indeterminate bar. */
  progress(current: number, total?: number, unit?: string, message?: string): void {
    if (this.finished) return;
    validateProgress(current, total);
    this.lastCurrent = current;
    this.lastTotal = total;
    this.lastUnit = unit;
    this.client.enqueue(
      this.event(
        "progress.updated",
        message ?? this.describe(current, total, unit),
        total !== undefined
          ? { current, total, ...(unit ? { unit } : {}) }
          : undefined,
      ),
    );
  }

  /** Appends a log line without changing progress. */
  log(message: string, data?: Record<string, unknown>): void {
    if (this.finished) return;
    this.client.enqueue(this.event("log", message, undefined, data));
  }

  /** Marks the run completed and waits briefly for delivery. */
  async complete(message = "Completed", data?: Record<string, unknown>): Promise<void> {
    if (this.finished) return;
    this.finished = true;
    const progress =
      this.lastTotal !== undefined
        ? {
            current: this.lastTotal,
            total: this.lastTotal,
            ...(this.lastUnit ? { unit: this.lastUnit } : {}),
          }
        : undefined;
    this.client.enqueue(this.event("run.completed", message, progress, data));
    await this.client.flush(2000);
  }

  /** Marks the run failed and waits briefly for delivery. */
  async fail(message = "Failed", data?: Record<string, unknown>): Promise<void> {
    if (this.finished) return;
    this.finished = true;
    this.client.enqueue(this.event("run.failed", message, undefined, data));
    await this.client.flush(2000);
  }

  /** Waits for all queued events, not just this run's. */
  flush(timeoutMs = 5000): Promise<boolean> {
    return this.client.flush(timeoutMs);
  }

  private event(
    type: EventType,
    message: string,
    progress?: Progress,
    data?: Record<string, unknown>,
  ): ProgressEvent {
    return {
      version: EVENT_VERSION,
      event_id: randomUUID(),
      run_id: this.id,
      type,
      timestamp: nowIso(),
      message: clampMessage(message),
      ...(progress ? { progress } : {}),
      ...(data ? { data } : {}),
    };
  }

  private describe(current: number, total?: number, unit?: string): string {
    if (total === undefined) {
      return unit ? `${current} ${unit} processed` : `${current} steps processed`;
    }
    const suffix = unit ? ` ${unit}` : "";
    return `${current} / ${total}${suffix}`;
  }

  /** Uses the SDK's default client (configured from environment variables). */
  static start(options: RunOptions, client?: ProgressClient): ProgressRun {
    return (client ?? defaultClient()).start(options);
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

let sharedClient: ProgressClient | undefined;

/** Returns the lazily created default client. */
export function defaultClient(): ProgressClient {
  sharedClient ??= new ProgressClient();
  return sharedClient;
}

/** Creates an isolated client, useful for tests or multiple services. */
export function createClient(options: ClientOptions = {}): ProgressClient {
  return new ProgressClient(options);
}

/**
 * Runs `fn` inside a run, completing it on success and failing it on error.
 *
 * ```ts
 * await withRun({ title: "Indexing", total: 10 }, async (run) => {
 *   run.progress(1, 10, "files");
 * });
 * ```
 */
export async function withRun<T>(
  options: RunOptions,
  fn: (run: ProgressRun) => Promise<T> | T,
  client?: ProgressClient,
): Promise<T> {
  const run = ProgressRun.start(options, client);
  try {
    const result = await fn(run);
    await run.complete();
    return result;
  } catch (error) {
    await run.fail(error instanceof Error ? error.message : String(error));
    throw error;
  }
}
