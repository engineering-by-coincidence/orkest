# Herdr Desktop Plugin (`adapters/herdr`)

Herdr Desktop integration for `ork`, shipping two workspace looks on one shared data and action
layer (`adapters/herdr/shared/*.js`).

### Find a session

Agent tabs show the task alongside the space and host when there’s room. A custom tab title takes precedence.
Hover for the full title and agent name. When a task is missing, the tab uses the live terminal
title, agent name or tab number. Launch commands are ignored. A single pane shows the
agent and its branch or model below the tab.

A split tab lists the panes together. Each pane pairs its agent with its task. Hover over
the title or focus an action with the keyboard to show the controls for that pane. Herdr’s
split, zoom and close shortcuts still work from the terminal. The status row below the terminals
follows the widths of side-by-side panes. Stacked panes share that row. Zoom shows only the
selected pane’s details.

For custom layouts, use `ork-pane-title` as the 28px top header. Put the `pane-details` block from
the matching layout immediately below `main` in a non-resizable column. Keep the existing height
for this block if you prefer a different deck size.

Click the magnifier beside **Agents** in Amp or run **Orkest: Go to tab, space or agent** in
the command palette. Search across spaces by task, agent name, tab, space or machine.
Enter focuses the matching pane or previews a helper. Clear the search to create a tab or space.
Ctrl+D closes a single-pane tab.

In Amp, expand **Background tasks** under an agent to see its live jobs. Select a job to
preview it. The time is its age, including any time spent waiting. Hover for the original
name or search by either name in **Go to**. A request for input opens the group automatically.

Give a background job a short, public-safe description when launching it, for example
`hc run --bg --name checks --label 'ork.focus=Watch pull request checks' -- gh pr checks --watch`.
Without a description, Orkest uses a recognized command, script name or the short name.

To bind Cmd+P on macOS, merge `"cmd-p": "mod.open:ork-picker"` into the `"layout:ork-amp"` or
`"layout:ork"` section of `keys.json`. For a custom layout, use its name after `layout:`.
Remove this binding if you uninstall the plugin.

The **Floating Desk** keeps session actions such as snooze, worker follow and steering available
on demand. If a quota monitor is visible, `4` toggles it. Otherwise the desk has a Usage drawer.

### Coordination

Use the Herdr sidebar to find a terminal. The Orkest dock opens on **Coordination** across spaces.
Switching spaces keeps requests from all spaces in view. Shared worktrees and the build and test
gate cover this computer.
Expand a worktree to see the tasks. Sharing a checkout is a reason to coordinate before editing.
It does not establish that the sessions are writing to the same files.

The Orkest switch highlights queued checks and shows the count on hover. Requests for input take
priority. The gate lists commands in order of elapsed wait. Reasons explain why each command is queued.
Click the last check to see timings and history on this machine. Results cover all gated commands.

Start an agent from **+** beside the tabs. Herdr lists the agents installed on the selected machine.
Click a request or a task in a shared worktree to open that session’s actions and draft.
With panel focus, press `1` to pick a recipient, `2` for the launch form, `5` to go back or `R` to refresh.
The monitor icon opens **This machine**. **Pause for reboot** requests checkpoints. Check waiting agents, running
commands and [resume points](../../docs/quiet.md) before restarting. **Resume** allows new work.
When an agent needs input, the Orkest switch and its request light up. Click anywhere
on the request to inspect that session. Reduced motion keeps the highlight steady.

### File previews

In a Herdr space connected through Core, **Ctrl-click** on Linux or **Cmd-click** on macOS
on a path such as `./screenshots/result.png` or `/tmp/report.html`. Use an absolute path
or include a directory. A plain `ssh` command inside a local shell gives Herdr no machine
to fetch from. Local image and HTML links keep their usual behavior.

Both layouts use local `hc` to fetch the clicked image or report (under 8 MiB). PNG, JPEG, WebP
and GIF open inside Herdr. HTML opens in the local browser as a sandboxed static report.
Use inline styles and embedded images. Scripts and external assets are blocked.
Closing the preview discards the private copy. A crash can leave it under
`.ork-preview.*` in the Herdr app folder.

MP4 paths open in the desktop video player. Remote clips up to 256 MiB transfer in chunks
and pass a size and checksum check before playback. Keep the dialog open while watching.
Close it to cancel or discard the remote copy on this computer.

### Plain Look (`layouts/ork.json`)

- **`ork`** — right-hand dock panel (or floating window) showing agent sessions across spaces and
  connected machines (`Needs you`, `Recent completions`, `In progress`, `Earlier completions`,
  `Idle`, `Snoozed`), sub-agents from `ork status` and Herdr terminal records, direct harness
  launching (`claude`, `codex --no-daemon`, `agy`, `opencode`, `kiro-cli`), direct idle typing or
  `ork mail send` delivery, delegated worker `Follow` / `Steer` controls, and the `Usage` drawer
  with subscription quotas, Kiro credit details, OpenRouter balances and spending, and manual
  OpenAI/Gemini API balances.
- **`ork-pane`** — two-row status display showing the agent's Martian accent, harness icon, model
  and 4-bar effort meter, working/idle/needs-you status, current focus caption with clickable
  PR/MR/ticket links, live per-pane quota readout (including remote `ork.quota` labels), and a
  `Resume <name>` button on exited shell panes.
- **`ork-tabs`** — workspace tab strip with an `Orkest` dock toggle and attention dot beside `Files`
  and `Changes`.
- **`layouts/ork.json` and `layouts/ork.svg`** — workspace layout and preview wiring `ork`,
  `ork-pane`, and `ork-tabs` together.

### Winamp Look (`layouts/ork-amp.json`)

- **`ork-amp`** — brushed-steel Winamp rack panel and bottom VFD `usage-dock` (`role: "usage-dock"`),
  with continuous sub-agent tree rails, 6-column static EQ quota tray, and VFD `QUOTA MONITOR`.
  Both the bottom bar and the open monitor show the time until the five-hour quota resets alongside
  its percentage when the provider supplies a reset time.
- **`ork-amp-pane`** — Winamp terminal deck with `WindowShade` (30px), full (54px), and expanded
  (104px) modes, 5 VFD visualizers (`spectrum`, `wave`, `vu`, `spark`, `off`), phosphor presets,
  VFD fuel matrix, and `Resume <name>` on exited shell panes.
- **`ork-amp-tabs`** — single-line tabs with mini streaming EQ pip and `ORKEST` dock switch.
- **`ork-amp-side`** — brushed-metal sidebar for spaces, worktrees, machines, pinned agents, and
  custom drag-ordered agent lists.
- **`ork-amp-toast`** — VFD notification toast (falls back to plain styling outside `ork-amp`).
- **`ork-amp-deck`** — optional compact sidebar VFD mini-deck (`HERDR AMP`) installed alongside
  the layout; not mounted in `layouts/ork-amp.json` by default, available for custom layouts.
- **Themes** — `themes/ork-amp-silver.json` (light), `themes/ork-amp-subtle.json` (dark), and
  `themes/ork-amp-amber.json` (warm amber dark).

Because Herdr mods cannot import across sibling mod directories, `install.sh` copies each mod's
required `shared/*.js` files into `mods/<mod>/shared/`.

When starting Codex from a shell in Herdr, use `codex --no-daemon` so its hooks inherit the terminal
identity and can label the right pane. The built-in launch and resume buttons already do this.

## Install and Update

`install.sh` is POSIX `sh` (no Python or Node required) and installs both looks. By default it
targets `~/.config/herdr-app`, or `$HERDR_APP_HOME` when set:

```sh
./adapters/herdr/install.sh
```

If `ork` is not on your `PATH`, pass `--ork`:

```sh
./adapters/herdr/install.sh --ork ~/.local/bin/ork
```

`install.sh` resolves `--ork` (or `ork` on `PATH`) to an absolute path and writes it into the
installed `shared/ork-bin.js` copies so Herdr Desktop finds the binary even with a minimal GUI
`PATH`. Preview changes without writing anything with `--check`:

```sh
./adapters/herdr/install.sh --check
```

`install.sh` never follows symbolic links inside Herdr's home and never modifies `settings.json`,
`keys.json`, or `programs.json`.

## Select a Layout

`install.sh` never switches your active layout automatically:

- **Plain look:** run **`Orkest: Switch to Orkest Layout`** from the command palette (or pick
  **`ork`** under **Settings → Look → Layout**), then click **`Orkest`** in the tab bar (or run
  **`Orkest: Toggle Dock Panel`**) to open Coordination.
- **Winamp look:** run **`Orkest Amp: Switch to Orkest Amp Layout`** from the command palette (or
  pick **`ork-amp`** under **Settings → Look → Layout**). `layouts/ork-amp.json` pairs
  `ork-amp-subtle` (dark) and `ork-amp-silver` (light) automatically, or you can pick
  `ork-amp-amber` under **Settings → Look → Theme**. Click **`ORKEST`** in the tab bar to toggle
  the right-hand panel, or the bottom-right eject key to open the `usage-dock` quota monitor.

## Customize Without Losing Changes

`install.sh` records the SHA-256 checksum of every file it writes in
`$HERDR_APP_HOME/.ork-manifest`:

- **Direct edits are preserved.** Edited files under `~/.config/herdr-app/mods/ork*`, `layouts/`,
  or `themes/` are left untouched (`keep modified: <path>`) while unmodified files update.
- **Foreign files are preserved.** Any file not written by `install.sh` is left alone and reported
  as `keep foreign: <path>` on collision.
- **Cloning in Herdr.** Duplicate a mod or layout (`mod.clone` / `layout.clone`) under a custom
  name — or add `ork-amp-deck` as a sidebar block in a cloned layout — so updates continue cleanly.

## Remove

Remove every unmodified file written by `install.sh` (add `--check` to preview first):

```sh
./adapters/herdr/install.sh --remove
```

## Attribution

[LICENSE-APACHE](LICENSE-APACHE) (Apache-2.0) covers `mods/ork-tabs/*`, `mods/ork-amp-tabs/*`,
`mods/ork-amp-side/*`, `shared/sidebar.js`, `shared/navigation.js`, `shared/tab-strip.js`,
`layouts/ork.json`, and `layouts/ork-amp.json`, which
derive from Herdr's `sheet-tabs` and `sheet-side` mods and `main` layout and have been changed.
