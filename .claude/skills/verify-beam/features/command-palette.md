# Command palette

A searchable overlay for opening requests, revealing folders and running app commands (`Open Settings`, `Open Key Bindings`, `Open Environment Manager`).

## Sub-features

- `palette-open` opens with Cmd-P and shows `Recent` requests plus `Commands`.
- `palette-search` filters requests, folders and commands as the user types.
- `palette-run-command` runs the selected command with Return.
- `palette-close` dismisses with Escape.

## How to get to it (user POV)

- Press Cmd-P while Beam is focused. `AGENTS.md` still says Cmd-K; the running app responds to Cmd-P, so that doc is stale.

## Driving it with ax.sh

Preconditions:

- `doctor.sh` prints `READY`. The palette is closed.

- **Open.** `ax.sh key p cmd`. The tree gains `AXTextField Search requests, folders, and commands…`. A screenshot shows `RECENT > Sample Request` and `COMMANDS` with `Open Settings`, `Open Key Bindings`, `Open Environment Manager`.
- **Search.** `ax.sh key "Open Sett"`. The list narrows to `Open Settings` (screenshot).
- **Run.** `ax.sh keycode 36` (Return). The palette field disappears and the tree gains `AXPopUpButton Font size` and `AXButton Close`: the Settings dialog opened.
- **Close dialog.** `ax.sh click Close`.
- **Escape.** Reopen with Cmd-P, then `ax.sh keycode 53`. `ax.sh tree | grep -c "Search requests"` prints `0`.
- **Open a request.** Create a few requests first. Cmd-P, type part of a request name, Return. The row is selected in the tree, and `last_opened_request_id` in `$RUN/data/beam_local/<workspace>/local-state.toml` changes to that request's `request_id`. To map the id to a file, use `grep -l <id> $W/*.request.toml`.
- **Open Key Bindings.** Cmd-P, `ax.sh key "Open Key"`, Return. A screenshot shows a `Key Bindings` dialog that lists the shortcuts. Escape closes it.
- **Open Environment Manager.** Cmd-P, `ax.sh key "Open Env"`, Return. A screenshot shows a `Manage environment` dialog with the `Default` environment marked `Current`. Escape closes it.
- **Not yet driven:** selecting a folder to reveal it. Test it with a folder nested inside a collapsed folder; a folder at the root has no ancestors to expand.

Run on 2026-11-07. Evidence layout: `evidence/palette/` (screenshots 0 to 3).

Driven 2026-12-05: open, search, run, Escape, open a request, Key Bindings, Environment Manager. Evidence: `evidence/palette/`.

## Gotchas

- Without Beam frontmost the keystroke lands in another app. `ax.sh key` raises Beam first.
- The palette field's AX name is its placeholder, not what was typed. Use a screenshot to see typed text.
- The empty-query view lists up to 10 recent requests; a fresh data folder shows only `Sample Request`.
