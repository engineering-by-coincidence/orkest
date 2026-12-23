# Herdr Desktop Plugin (`adapters/herdr`)

Plain-look Herdr Desktop integration for `ork`. It ships three GPUI mods and one workspace layout:

- **`ork`** — right-hand dock panel (or floating window) showing all agent sessions across spaces
  and connected machines (`Needs you`, `Recent completions`, `In progress`, `Earlier completions`,
  `Idle`, `Snoozed`), sub-agents from `ork status` and Herdr terminal records, direct harness
  launching (`claude`, `codex --no-daemon`, `agy`, `opencode`, `kiro-cli`), direct idle typing or
  `ork mail send` delivery, delegated worker `Follow` / `Steer` controls, and the `Usage` drawer
  with subscription quotas, Kiro credit details, OpenRouter balances and spending, and manual
  OpenAI/Gemini API balances.
- **`ork-pane`** — two-row terminal header showing the agent's Martian accent, harness icon, model
  and 4-bar effort meter, working/idle/needs-you status, current focus caption with clickable
  PR/MR/ticket links, live per-pane quota readout (including remote `ork.quota` labels), and a
  `Resume <name>` button on exited shell panes.
- **`ork-tabs`** — workspace tab strip with an `Orkest` dock toggle and attention dot beside `Files`
  and `Changes`.
- **`layouts/ork.json` and `layouts/ork.svg`** — workspace layout and preview wiring `ork`,
  `ork-pane`, and `ork-tabs` together.

Shared pure modules and controllers live in `adapters/herdr/shared/*.js`. Because Herdr mods cannot
import across sibling mod directories, `install.sh` copies each mod's required `shared/*.js` files
into `mods/<mod>/shared/`.

## Install and Update

`install.sh` is POSIX `sh` (no Python or Node required). By default it targets
`~/.config/herdr-app`, or `$HERDR_APP_HOME` when set:

```sh
./adapters/herdr/install.sh
```

If `ork` is not on your default `PATH` (or is installed under another path such as
`~/.local/bin/ork2`), pass `--ork`:

```sh
./adapters/herdr/install.sh --ork ~/.local/bin/ork2
```

`install.sh` resolves `--ork` (or `ork` on `PATH`) to an absolute path and writes it into the
installed `shared/ork-bin.js` copies so Herdr Desktop finds the binary even with a minimal GUI
`PATH`.

To preview what an install or update would change without touching Herdr's home:

```sh
./adapters/herdr/install.sh --check
```

Re-run `./adapters/herdr/install.sh` at any time to update untouched files to the latest version.
`install.sh` never follows symbolic links inside Herdr's home and never modifies `settings.json`,
`keys.json`, or `programs.json`.

## Select the Layout

`install.sh` never switches your active layout automatically. To activate the layout in Herdr:

1. Open the command palette in Herdr and run **`Orkest: Switch to Orkest Layout`** (or choose
   **`ork`** under **Settings → Look → Layout**).
2. Click **`Orkest`** at the right end of the tab bar (or run **`Orkest: Toggle Dock Panel`**) to
   open the agents and usage dock.

## Customize Without Losing Changes

`install.sh` records the SHA-256 checksum of every file it writes in
`$HERDR_APP_HOME/.ork-manifest`:

- **Direct edits are preserved.** If you edit an installed file in `~/.config/herdr-app/mods/ork*`
  or `layouts/ork.json`, later runs of `install.sh` (and `install.sh --remove`) detect that its
  checksum changed, leave your file untouched, and print `keep modified: <path>` while updating all
  other unmodified files.
- **Foreign files are preserved.** Any file in Herdr's home that was not written by `install.sh` is
  left alone and reported as `keep foreign: <path>` on collision.
- **Cloning in Herdr.** You can also duplicate a mod or layout inside Herdr (`mod.clone` /
  `layout.clone`) under a new name so `ork` updates continue cleanly alongside your custom copy.

## Remove

To remove every unmodified file written by `install.sh` while leaving user-edited and foreign files
in place:

```sh
./adapters/herdr/install.sh --remove
```

Add `--check` (`./adapters/herdr/install.sh --remove --check`) to preview removals first.

## Attribution

`mods/ork-tabs/*` and `shared/sidebar.js` derive from Herdr's `sheet-tabs` mod, and
`layouts/ork.json` clones Herdr's `main` layout. Herdr is licensed under Apache-2.0; the text is in
[LICENSE-APACHE](LICENSE-APACHE).
