#!/bin/sh
# Builds "~/Applications/Ork Quota.app" (ork.quota-bar) and installs its login LaunchAgent.
set -eu

here="$(cd "$(dirname "$0")" && pwd -P)"
mode="install"; login=1; ork_arg=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --no-login) login=0; shift ;;
        --check) [ "$mode" = "install" ] || { echo "install.sh: conflicting options" >&2; exit 2; }; mode="check"; shift ;;
        --remove) [ "$mode" = "install" ] || { echo "install.sh: conflicting options" >&2; exit 2; }; mode="remove"; shift ;;
        --ork) [ "$#" -ge 2 ] || { echo "install.sh: --ork needs a path" >&2; exit 2; }; ork_arg="$2"; shift 2 ;;
        --ork=*) ork_arg="${1#--ork=}"; shift ;;
        -h|--help) echo "usage: install.sh [--ork <path>] [--no-login] [--check] [--remove]"; exit 0 ;;
        *) echo "install.sh: unknown option: $1" >&2; exit 2 ;;
    esac
done

app="${ORK_QUOTA_APP:-$HOME/Applications/Ork Quota.app}"
label="ork.quota-bar"
plist="$HOME/Library/LaunchAgents/$label.plist"
binary="$app/Contents/MacOS/OrkQuota"
info_plist="$app/Contents/Info.plist"
domain="gui/$(id -u)"; service="$domain/$label"

if [ "$mode" = "remove" ]; then
    if [ -e "$app" ] && ! grep -q "<string>$label</string>" "$info_plist" 2>/dev/null; then
        echo "install.sh: $app is not the app that this script builds; it stays" >&2
        exit 1
    fi
    command -v launchctl >/dev/null 2>&1 && { launchctl bootout "$service" >/dev/null 2>&1 || true; }
    if [ -e "$plist" ] || [ -L "$plist" ]; then rm -f "$plist"; echo "removed $plist"; fi
    if [ -e "$app" ] || [ -L "$app" ]; then rm -rf "$app"; echo "removed $app"; fi
    exit 0
fi

resolve_ork() {
    c="$1"
    if [ -z "$c" ]; then
        c="$(command -v ork 2>/dev/null || true)"
        [ -n "$c" ] || { echo "install.sh: ork is not on PATH; pass --ork <path>" >&2; exit 1; }
    fi
    case "$c" in */*) ;; *) c="$(command -v "$c" 2>/dev/null || true)" ;; esac
    [ -n "$c" ] && [ -x "$c" ] && [ ! -d "$c" ] || { echo "install.sh: ${1:-ork} is not an executable file" >&2; exit 1; }
    printf '%s/%s\n' "$(cd "$(dirname "$c")" && pwd -P)" "$(basename "$c")"
}

check_xcode() {
    if ! command -v xcrun >/dev/null 2>&1 || ! xcrun --find swiftc >/dev/null 2>&1; then
        echo "install.sh: Xcode command line tools (xcrun swiftc) are missing; run: xcode-select --install" >&2
        exit 1
    fi
}

xml_esc() { printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }

ork_path="$(resolve_ork "$ork_arg")"
sources="Read.swift Model.swift TitleView.swift MenuBuilder.swift main.swift"
build_hash="$(cd "$here" && cat $sources install.sh | shasum -a 256 | cut -c1-16):$ork_path"
esc_hash="$(xml_esc "$build_hash")"; esc_ork="$(xml_esc "$ork_path")"; esc_bin="$(xml_esc "$binary")"

installed_hash=""
[ -f "$info_plist" ] && installed_hash="$(sed -n 's|.*<key>OrkBuildHash</key><string>\(.*\)</string>.*|\1|p' "$info_plist" | head -n 1)"
needs_build=1
[ -x "$binary" ] && [ "$installed_hash" = "$esc_hash" ] && needs_build=0

if [ "$mode" = "check" ]; then
    if [ "$needs_build" = 1 ]; then check_xcode; echo "would build $app (ork: $ork_path)"; else echo "up to date: $app (ork: $ork_path)"; fi
    [ "$login" = 1 ] && echo "would configure launch agent $plist" || echo "launch agent skipped (--no-login)"
    exit 0
fi

if [ "$needs_build" = 1 ]; then
    check_xcode
    mkdir -p "$app/Contents/MacOS"
    cache_dir="${ORK_SWIFT_MODULE_CACHE:-${TMPDIR:-/tmp}/ork-quota-module-cache-$(id -u)}"
    mkdir -p "$cache_dir"
    (cd "$here" && xcrun swiftc -O -swift-version 5 -module-cache-path "$cache_dir" -framework AppKit -o "$binary" $sources)
    cat > "$info_plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Ork Quota</string><key>CFBundleDisplayName</key><string>Ork Quota</string>
  <key>CFBundleIdentifier</key><string>$label</string><key>CFBundleExecutable</key><string>OrkQuota</string>
  <key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string><key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>OrkCommand</key><string>$esc_ork</string>
  <key>OrkBuildHash</key><string>$esc_hash</string>
</dict></plist>
EOF
    codesign --force --sign - "$app" >/dev/null 2>&1 || echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
    echo "built $app"
else
    echo "unchanged: $app (not rebuilt)"
fi

if [ "$login" = 1 ]; then
    mkdir -p "$(dirname "$plist")"
    cat > "$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array><string>$esc_bin</string></array>
  <key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
</dict></plist>
EOF
    launchctl bootout "$service" >/dev/null 2>&1 || true
    tries=0; while launchctl print "$service" >/dev/null 2>&1 && [ "$tries" -lt 50 ]; do sleep 0.1; tries=$((tries + 1)); done
    launchctl bootstrap "$domain" "$plist"
    echo "started $label ($plist)"
fi
