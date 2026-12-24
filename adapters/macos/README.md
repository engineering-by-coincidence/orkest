# macOS menu bar quota

`Ork Quota.app` (`ork.quota-bar`) shows `ork quota --json` in the macOS menu bar: full provider
pills, compact weekly numbers or an icon-only gauge (double-click to cycle), with collapsible
per-account limits, reset times, credit balances, pace ranking and an option to hide while Herdr
is active.

## Install and update

Requires the Xcode command line tools (`xcode-select --install`).

```sh
sh adapters/macos/install.sh                        # uses ork on PATH
sh adapters/macos/install.sh --ork ~/.local/bin/ork
sh adapters/macos/install.sh --no-login             # build the app without the LaunchAgent
sh adapters/macos/install.sh --check                # print what would change
```

Re-run the same command to update; unchanged sources keep the existing binary so macOS privacy
permissions are preserved. Both install and `--remove` stop without changing anything if the app or
LaunchAgent path is a symbolic link or carries another identifier.

## Remove

```sh
sh adapters/macos/install.sh --remove
```
