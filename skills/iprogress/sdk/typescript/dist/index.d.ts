/**
 * iProgress TypeScript SDK (Node.js 22+).
 *
 * Events are buffered in a bounded queue and delivered in the background with
 * at most three retries. A missing or unavailable service never throws into the
 * caller: events are dropped with a warning after the SDK gives up.
 */
export declare const EVENT_VERSION: 1;
export declare const DEFAULT_PORT = 43127;
export declare const MAX_QUEUE = 256;
export declare const MAX_RETRIES = 3;
export declare const MAX_MESSAGE_CHARS = 4096;
export type EventType = "run.started" | "progress.updated" | "log" | "run.completed" | "run.failed";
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
/**
 * Validates one event against the version 1 contract. Returns a list of human
 * readable problems; an empty list means the event is valid.
 */
export declare function validateEvent(value: unknown): string[];
/**
 * One progress reporter. Events are queued immediately; they are delivered in
 * the background and preserve order.
 */
export declare class ProgressClient {
    readonly baseUrl: string;
    readonly dataDir: string;
    private readonly explicitToken?;
    private readonly enabled;
    private readonly warn;
    private readonly fetchImpl;
    private readonly requestTimeoutMs;
    private readonly queue;
    private readonly waiters;
    private readonly lastWarnAt;
    private tokenCache?;
    private timer;
    private flushing;
    private dropped;
    constructor(options?: ClientOptions);
    get queued(): number;
    get droppedCount(): number;
    start(options: RunOptions): ProgressRun;
    /** Waits until the queue drains, or until the timeout expires. */
    flush(timeoutMs?: number): Promise<boolean>;
    /** Applies a single event from a run and returns immediately. */
    enqueue(event: ProgressEvent): void;
    private idle;
    private schedule;
    private settle;
    private pump;
    private deliver;
    private send;
    private token;
    private warnThrottled;
}
/** A single run created by `ProgressClient.start` or `ProgressRun.start`. */
export declare class ProgressRun {
    readonly id: string;
    readonly title: string;
    private readonly client;
    private lastTotal?;
    private lastUnit?;
    private lastCurrent;
    private finished;
    /** @internal Use `ProgressClient.start` or `ProgressRun.start`. */
    constructor(client: ProgressClient, id: string, title: string, total: number | undefined, unit: string | undefined, current: number);
    /** Reports progress. Omit `total` for an indeterminate bar. */
    progress(current: number, total?: number, unit?: string, message?: string): void;
    /** Appends a log line without changing progress. */
    log(message: string, data?: Record<string, unknown>): void;
    /** Marks the run completed and waits briefly for delivery. */
    complete(message?: string, data?: Record<string, unknown>): Promise<void>;
    /** Marks the run failed and waits briefly for delivery. */
    fail(message?: string, data?: Record<string, unknown>): Promise<void>;
    /** Waits for all queued events, not just this run's. */
    flush(timeoutMs?: number): Promise<boolean>;
    private event;
    private describe;
    /** Uses the SDK's default client (configured from environment variables). */
    static start(options: RunOptions, client?: ProgressClient): ProgressRun;
}
/** Returns the lazily created default client. */
export declare function defaultClient(): ProgressClient;
/** Creates an isolated client, useful for tests or multiple services. */
export declare function createClient(options?: ClientOptions): ProgressClient;
/**
 * Runs `fn` inside a run, completing it on success and failing it on error.
 *
 * ```ts
 * await withRun({ title: "Indexing", total: 10 }, async (run) => {
 *   run.progress(1, 10, "files");
 * });
 * ```
 */
export declare function withRun<T>(options: RunOptions, fn: (run: ProgressRun) => Promise<T> | T, client?: ProgressClient): Promise<T>;
//# sourceMappingURL=index.d.ts.map