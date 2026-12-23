# Plasma 6 quota widget

`ork.quota` shows `ork quota --json` in a KDE Plasma 6 panel or desktop applet: an icon or compact numbers on the panel with hover details, and a popup with expandable per-account windows, reset times, pace notes, credit balances and a refresh button.

## Install and update

```sh
sh adapters/plasma/install.sh                        # uses ork on PATH
sh adapters/plasma/install.sh --ork ~/.local/bin/ork2
sh adapters/plasma/install.sh --check                # print what would change
```

Add **Ork Quota** from **Add Widgets** in Plasma 6. Re-run `install.sh` after updating `ork` or this repository.

## Remove

```sh
sh adapters/plasma/install.sh --remove
```
