/**
 * OpenCode TUI part for the iProgress host plugin.
 *
 * The module default-exports an object that works with both OpenCode V2
 * (`id` + `setup`) and V1 (`id` + `tui`) loaders. The TUI renders active
 * iProgress runs in the sidebar and in compact footer slots, and calls
 * `markRendered()` only from those slot components so the UI lease is renewed
 * only while progress is actually on screen.
 */

import { For, Show, createEffect, createSignal } from "solid-js";
import {
  ProgressController,
  formatCount,
  formatElapsed,
  percentLabel,
  progressBar,
  progressFraction,
  resolvePluginConfig,
  singleLine,
  truncate,
  type PluginOptions,
  type ProgressView,
} from "./core.js";

interface Palette {
  text: any;
  muted: any;
  primary: any;
  success: any;
  error: any;
  warning: any;
  border: any;
}

const FALLBACK = {
  text: "#e2e8f0",
  muted: "#94a3b8",
  primary: "#38bdf8",
  success: "#22c55e",
  error: "#ef4444",
  warning: "#f59e0b",
  border: "#334155",
};

export function paletteOf(theme: any): Palette {
  const text = theme?.text;
  const isV2 = text && typeof text === "object";
  return {
    text: (isV2 ? text.base : text) ?? FALLBACK.text,
    muted: (isV2 ? text.muted : theme?.textMuted) ?? FALLBACK.muted,
    primary:
      (isV2 ? text.action?.primary?.base ?? text.action?.primary?.$focused : theme?.primary ?? theme?.accent) ??
      FALLBACK.primary,
    success: (isV2 ? text.feedback?.success?.base : theme?.success) ?? FALLBACK.success,
    error: (isV2 ? text.feedback?.error?.base : theme?.error) ?? FALLBACK.error,
    warning: (isV2 ? text.feedback?.warning?.base : theme?.warning) ?? FALLBACK.warning,
    border: (isV2 ? theme?.border?.base : theme?.border) ?? FALLBACK.border,
  };
}

function env(): Record<string, string | undefined> {
  const proc = (globalThis as any).process;
  return proc?.env ?? {};
}

interface Store {
  controller: ProgressController;
  view: () => ProgressView;
  dispose: () => void;
}

function createStore(options: PluginOptions | undefined): Store | null {
  const config = resolvePluginConfig(options ?? {}, env());
  if (!config.enabled) return null;
  const controller = new ProgressController(config);
  const [view, setView] = createSignal<ProgressView>(controller.view());
  const unsubscribe = controller.subscribe(setView);
  controller.start();
  let disposed = false;
  return {
    controller,
    view,
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      controller.stop();
      setView({
        active: [],
        activeCount: 0,
        lastFinished: null,
        connected: false,
        hasSnapshot: false,
        now: Date.now(),
      });
    },
  };
}

function RunCard(props: {
  run: any;
  now: number;
  palette: () => Palette;
}) {
  const title = () => truncate(singleLine(props.run.title) || "Untitled task", 30);
  const message = () => truncate(singleLine(props.run.message), 36);
  const progress = () => props.run.progress;
  const fraction = () => progressFraction(progress());
  const percent = () => percentLabel(progress());
  const count = () => formatCount(progress());
  const elapsed = () => formatElapsed(props.run.started_at, props.now);
  const bar = () => progressBar(progress(), 22, props.now);
  return (
    <box flexDirection="column">
      <box flexDirection="row" justifyContent="space-between" gap={1}>
        <text fg={props.palette().text}>
          <b>{title()}</b>
        </text>
        <text fg={fraction() === null ? props.palette().muted : props.palette().primary}>
          {percent()}
        </text>
      </box>
      <text fg={props.palette().primary}>{bar()}</text>
      <box flexDirection="row" justifyContent="space-between" gap={1}>
        <text fg={props.palette().muted}>{count()}</text>
        <text fg={props.palette().muted}>{elapsed()}</text>
      </box>
      <Show when={message() && message() !== singleLine(props.run.title)}>
        <text fg={props.palette().muted}>{message()}</text>
      </Show>
    </box>
  );
}

function ProgressSidebar(props: {
  controller: ProgressController;
  view: () => ProgressView;
  palette: () => Palette;
}) {
  createEffect(() => {
    if (props.view().active.length > 0) props.controller.markRendered();
  });
  const p = () => props.palette();
  return (
    <Show when={props.view().active.length > 0}>
      <box flexDirection="column" gap={1} paddingTop={1}>
        <box flexDirection="row" gap={1}>
          <text fg={p().primary}>
            <b>iProgress</b>
          </text>
          <Show when={!props.view().connected}>
            <text fg={p().warning}>reconnecting</text>
          </Show>
          <Show when={props.view().activeCount > props.view().active.length}>
            <text fg={p().muted}>+{props.view().activeCount - props.view().active.length}</text>
          </Show>
        </box>
        <For each={props.view().active}>
          {(run) => <RunCard run={run} now={props.view().now} palette={p} />}
        </For>
      </box>
    </Show>
  );
}

function ProgressCompact(props: {
  controller: ProgressController;
  view: () => ProgressView;
  palette: () => Palette;
}) {
  createEffect(() => {
    if (props.view().activeCount > 0) props.controller.markRendered();
  });
  const p = () => props.palette();
  const top = () => props.view().active[0];
  const title = () => truncate(singleLine(top()?.title) || "Untitled task", 18);
  const extra = () => {
    const count = props.view().activeCount - 1;
    return count > 0 ? ` +${count}` : "";
  };
  return (
    <Show when={props.view().activeCount > 0}>
      <box flexDirection="row" gap={1} flexShrink={0}>
        <text fg={p().primary}>
          <b>iProgress</b>
        </text>
        <Show when={!props.view().connected}>
          <text fg={p().warning}>!</text>
        </Show>
        <text fg={p().primary}>{progressBar(top()?.progress, 10, props.view().now)}</text>
        <text fg={p().text}>
          {title()} {percentLabel(top()?.progress)}
          {extra()}
        </text>
      </box>
    </Show>
  );
}

/** OpenCode V1 TUI plugin entrypoint. */
export async function tui(api: any, options?: PluginOptions): Promise<void> {
  const store = createStore(options);
  if (!store) return;
  api.lifecycle?.onDispose?.(() => store.dispose());
  api.slots.register({
    order: 225,
    slots: {
      sidebar_content(ctx: any) {
        return (
          <ProgressSidebar
            controller={store.controller}
            view={store.view}
            palette={() => paletteOf(ctx?.theme?.current ?? ctx?.theme)}
          />
        );
      },
      home_bottom(ctx: any) {
        return (
          <ProgressCompact
            controller={store.controller}
            view={store.view}
            palette={() => paletteOf(ctx?.theme?.current ?? ctx?.theme)}
          />
        );
      },
      session_prompt_right(ctx: any) {
        return (
          <ProgressCompact
            controller={store.controller}
            view={store.view}
            palette={() => paletteOf(ctx?.theme?.current ?? ctx?.theme)}
          />
        );
      },
    },
  });
}

/** OpenCode V2 TUI plugin entrypoint. */
export function setup(context: any): (() => void) | undefined {
  const store = createStore(context?.options);
  if (!store) return undefined;
  const palette = () => paletteOf(context?.theme);
  const register = (claim: Record<string, unknown>): (() => void) => {
    try {
      return context.ui.slot(claim) ?? (() => {});
    } catch {
      return () => {};
    }
  };
  const disposers = [
    register({
      append: "sidebar.content",
      render: () => (
        <ProgressSidebar controller={store.controller} view={store.view} palette={palette} />
      ),
    }),
    register({
      append: "home.footer.status",
      render: () => (
        <ProgressCompact controller={store.controller} view={store.view} palette={palette} />
      ),
    }),
    register({
      append: "prompt.footer.status",
      render: () => (
        <ProgressCompact controller={store.controller} view={store.view} palette={palette} />
      ),
    }),
  ];
  return () => {
    for (const dispose of disposers) {
      try {
        dispose();
      } catch {
        // Slot may already be gone during plugin unload.
      }
    }
    store.dispose();
  };
}

const plugin = {
  id: "iprogress",
  tui,
  setup,
};

export default plugin;
