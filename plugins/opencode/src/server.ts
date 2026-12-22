/**
 * Server part for OpenCode V2 packages.
 *
 * The actual display and UI lease live in the TUI part (`./tui`). Exporting a
 * minimal server part lets V2 packages be listed once in `opencode.json(c)`;
 * OpenCode then loads the TUI part automatically. V1 users configure the TUI
 * entrypoint directly (see README).
 */

export default {
  id: "iprogress",
  setup() {},
};
