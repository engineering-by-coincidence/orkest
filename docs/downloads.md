# Install a release

Open [the latest release](https://github.com/engineering-by-coincidence/orkest/releases/latest)
and pick the archive for your computer. The two source archives are for building from scratch.

| Computer | Download |
| --- | --- |
| Mac with Apple silicon (M series) | [ork-macos-arm64.tar.gz](https://github.com/engineering-by-coincidence/orkest/releases/latest/download/ork-macos-arm64.tar.gz) |
| Mac with an Intel processor | [ork-macos-x86_64.tar.gz](https://github.com/engineering-by-coincidence/orkest/releases/latest/download/ork-macos-x86_64.tar.gz) |
| Linux on Intel or AMD | [ork-linux-x86_64.tar.gz](https://github.com/engineering-by-coincidence/orkest/releases/latest/download/ork-linux-x86_64.tar.gz) |
| Linux on ARM64 | [ork-linux-arm64.tar.gz](https://github.com/engineering-by-coincidence/orkest/releases/latest/download/ork-linux-arm64.tar.gz) |

On a Mac, **About This Mac** shows the chip or processor. The Mac builds have no Apple notarization.
If your Mac requires a notarized download, use the [source installation](../README.md#install).

## Install or update

Open Herdr Desktop once to create its settings folder. Start at least one supported agent CLI
so it has a configuration to connect to. Extract the archive, open a terminal in the extracted
folder and run the following command.

```sh
sh install.sh
```

The installer puts `ork` in `~/.local/bin`, runs `ork setup` for the agent tools on this account
and installs both Herdr layouts when Herdr is present. It leaves your active layout alone.
Keep `~/.local/bin` on your shell's `PATH`. The [setup notes](../README.md#install) explain the
trust decisions for each agent tool. Run `ork setup --check` to check your installation.

In Herdr, choose **Settings → Look → Layout** and select **ork** or **ork-amp**.
Click **Orkest** to open **Coordination**. Choose **Message** to find a recipient or **New** to launch an agent.

The [Mac menu bar app](../adapters/macos/README.md) and [Plasma widget](../adapters/plasma/README.md)
are optional and have their own installers.
