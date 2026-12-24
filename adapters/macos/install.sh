#!/bin/sh
# Builds "~/Applications/Ork Quota.app" (ork.quota-bar) and installs its login LaunchAgent.
set -eu

die() {
    echo "install.sh: $1" >&2
    exit "${2:-1}"
}

here="$(cd "$(dirname "$0")" && pwd -P)"
mode="install"
login=1
ork_arg=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --no-login)
            login=0
            shift
            ;;
        --check)
            [ "$mode" = "install" ] || die "conflicting options" 2
            mode="check"
            shift
            ;;
        --remove)
            [ "$mode" = "install" ] || die "conflicting options" 2
            mode="remove"
            shift
            ;;
        --ork)
            [ "$#" -ge 2 ] || die "--ork needs a path" 2
            ork_arg="$2"
            shift 2
            ;;
        --ork=*)
            ork_arg="${1#--ork=}"
            shift
            ;;
        -h|--help)
            echo "usage: install.sh [--ork <path>] [--no-login] [--check] [--remove]"
            exit 0
            ;;
        *)
            die "unknown option: $1" 2
            ;;
    esac
done

app="${ORK_QUOTA_APP:-$HOME/Applications/Ork Quota.app}"
label="ork.quota-bar"
plist="$HOME/Library/LaunchAgents/$label.plist"
binary="$app/Contents/MacOS/OrkQuota"
info_plist="$app/Contents/Info.plist"
domain="gui/$(id -u)"
service="$domain/$label"

plist_has_label() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 1
    tr '\n\r\t' '   ' < "$1" | grep -q '<key>'"$2"'</key> *<string>ork\.quota-bar</string>'
}

check_app() {
    [ ! -L "$app" ] || die "$app is a symbolic link; leaving it alone"
    if [ -e "$app" ]; then
        if [ ! -d "$app" ] || [ -L "$app/Contents" ] || [ -L "$app/Contents/MacOS" ] \
            || [ -L "$binary" ] || ! plist_has_label "$info_plist" CFBundleIdentifier; then
            die "$app does not have bundle identifier $label; leaving it alone"
        fi
    fi
}

check_plist() {
    [ ! -L "$plist" ] || die "$plist is a symbolic link; leaving it alone"
    if [ -e "$plist" ] && ! plist_has_label "$plist" Label; then
        die "$plist does not have label $label; leaving it alone"
    fi
}

# launchctl does not wait for the end of a service. It answers 113 once the service is gone.
unload() {
    launchctl bootout "$service" >/dev/null 2>&1 || true
    tries=0
    while [ "$tries" -lt 200 ]; do
        code=0
        launchctl print "$service" >/dev/null 2>&1 || code=$?
        [ "$code" -ne 113 ] || return 0
        sleep 0.1
        tries=$((tries + 1))
    done
    return 1
}

if [ "$mode" = "remove" ]; then
    check_app
    check_plist
    if command -v launchctl >/dev/null 2>&1; then
        unload || die "$label does not end; nothing was removed"
    fi
    if [ -e "$plist" ]; then
        rm -f "$plist"
        echo "removed $plist"
    fi
    if [ -e "$app" ]; then
        rm -rf "$app"
        echo "removed $app"
    fi
    exit 0
fi

check_app
if [ "$login" = 1 ]; then
    check_plist
fi

resolve_ork() {
    candidate="$1"
    if [ -z "$candidate" ]; then
        candidate="$(command -v ork 2>/dev/null || true)"
        [ -n "$candidate" ] || die "ork is not on PATH; pass --ork <path>"
    fi
    case "$candidate" in
        */*) ;;
        *) candidate="$(command -v "$candidate" 2>/dev/null || true)" ;;
    esac
    if [ -z "$candidate" ] || [ ! -x "$candidate" ] || [ -d "$candidate" ]; then
        die "${1:-ork} is not an executable file"
    fi
    printf '%s/%s\n' "$(cd "$(dirname "$candidate")" && pwd -P)" "$(basename "$candidate")"
}

check_xcode() {
    if ! command -v xcrun >/dev/null 2>&1 || ! xcrun --find swiftc >/dev/null 2>&1; then
        die "Xcode command line tools (xcrun swiftc) are missing; run: xcode-select --install"
    fi
}

xml_escape() {
    printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'
}

ork_path="$(resolve_ork "$ork_arg")"
sources="Read.swift Model.swift Credits.swift Pools.swift Lanes.swift TitleView.swift MenuBuilder.swift main.swift"
build_hash="$(cd "$here" && cat $sources install.sh | shasum -a 256 | cut -c1-16):$ork_path"
escaped_hash="$(xml_escape "$build_hash")"
escaped_ork="$(xml_escape "$ork_path")"
escaped_binary="$(xml_escape "$binary")"

installed_hash=""
if [ -f "$info_plist" ]; then
    hash_pattern='s|.*<key>OrkBuildHash</key><string>\(.*\)</string>.*|\1|p'
    installed_hash="$(sed -n "$hash_pattern" "$info_plist" | head -n 1)"
fi
needs_build=1
if [ -x "$binary" ] && [ "$installed_hash" = "$escaped_hash" ]; then
    needs_build=0
fi

if [ "$mode" = "check" ]; then
    if [ "$needs_build" = 1 ]; then
        check_xcode
        echo "would build $app (ork: $ork_path)"
    else
        echo "up to date: $app (ork: $ork_path)"
    fi
    if [ "$login" = 1 ]; then
        echo "would configure launch agent $plist"
    else
        echo "launch agent skipped (--no-login)"
    fi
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
  <key>CFBundleName</key><string>Ork Quota</string>
  <key>CFBundleDisplayName</key><string>Ork Quota</string>
  <key>CFBundleIdentifier</key><string>$label</string>
  <key>CFBundleExecutable</key><string>OrkQuota</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>OrkCommand</key><string>$escaped_ork</string>
  <key>OrkBuildHash</key><string>$escaped_hash</string>
</dict></plist>
EOF
    if ! codesign --force --sign - "$app" >/dev/null 2>&1; then
        echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
    fi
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
  <key>ProgramArguments</key><array><string>$escaped_binary</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
</dict></plist>
EOF
    unload || die "the $label that is running does not end; log in again to start the new one"
    launchctl bootstrap "$domain" "$plist"
    echo "started $label ($plist)"
fi
