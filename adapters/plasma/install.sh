#!/bin/sh
# Installs the Plasma 6 widget ork.quota into ~/.local/share/plasma/plasmoids/ork.quota.
set -eu

die() {
    echo "install.sh: $1" >&2
    exit "${2:-1}"
}

here="$(cd "$(dirname "$0")" && pwd -P)"
mode="install"
ork_arg=""

while [ "$#" -gt 0 ]; do
    case "$1" in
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
            echo "usage: install.sh [--ork <path>] [--check] [--remove]"
            exit 0
            ;;
        *)
            die "unknown option: $1" 2
            ;;
    esac
done

target="${XDG_DATA_HOME:-$HOME/.local/share}/plasma/plasmoids/ork.quota"
widget_id="ork.quota"

has_widget_id() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 1
    tr '\n\r\t' '   ' < "$1" | grep -q "\"Id\" *: *\"$widget_id\""
}

check_target() {
    [ ! -L "$target" ] || die "$target is a symbolic link; leaving it alone"
    if [ -e "$target" ]; then
        if [ ! -d "$target" ] || ! has_widget_id "$target/metadata.json"; then
            die "$target does not have widget id $widget_id; leaving it alone"
        fi
    fi
}

check_target
if [ "$mode" = "remove" ]; then
    if [ -e "$target" ]; then
        rm -rf "$target"
        echo "removed $target"
    fi
    exit 0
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

ork_path="$(resolve_ork "$ork_arg")"
qml_escaped="$(printf '%s' "$ork_path" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')"

render_qml() {
    awk -v cmd="$qml_escaped" '
        $0 ~ /readonly property string orkCommand:/ {
            print "    readonly property string orkCommand: \"" cmd "\""
            next
        }
        { print }
    ' "$here/contents/ui/main.qml"
}

is_current() {
    [ -f "$target/metadata.json" ] && [ -f "$target/contents/ui/panel.js" ] || return 1
    [ -f "$target/contents/ui/quota.js" ] && [ -f "$target/contents/ui/main.qml" ] || return 1
    cmp -s "$here/metadata.json" "$target/metadata.json" || return 1
    cmp -s "$here/contents/ui/panel.js" "$target/contents/ui/panel.js" || return 1
    cmp -s "$here/contents/ui/quota.js" "$target/contents/ui/quota.js" || return 1
    tmp_qml="$(mktemp "${TMPDIR:-/tmp}/ork-plasma-qml.XXXXXX")"
    render_qml > "$tmp_qml"
    same=0
    cmp -s "$tmp_qml" "$target/contents/ui/main.qml" && same=1
    rm -f "$tmp_qml"
    [ "$same" = 1 ]
}

if [ "$mode" = "check" ]; then
    if is_current; then
        echo "up to date: $target (ork: $ork_path)"
    else
        echo "would install $target (ork: $ork_path)"
    fi
    exit 0
fi

if is_current; then
    echo "unchanged: $target"
    exit 0
fi

parent="$(dirname "$target")"
mkdir -p "$parent"
stage="$(mktemp -d "$parent/.ork.quota.new.XXXXXX")"
old="$parent/.ork.quota.old.$$"
rm -rf "$old"
cleanup_stage() {
    if [ ! -e "$target" ] && [ -d "$old" ]; then
        mv "$old" "$target" 2>/dev/null || true
    fi
    if [ -n "$stage" ] && [ -d "$stage" ]; then
        rm -rf "$stage"
    fi
    if [ -e "$target" ] && [ -d "$old" ]; then
        rm -rf "$old"
    fi
}
trap cleanup_stage EXIT INT TERM

mkdir -p "$stage/contents/ui"
cp "$here/metadata.json" "$stage/metadata.json"
cp "$here/contents/ui/panel.js" "$stage/contents/ui/panel.js"
cp "$here/contents/ui/quota.js" "$stage/contents/ui/quota.js"
render_qml > "$stage/contents/ui/main.qml"
chmod -R u+rwX,go+rX "$stage"
if [ -e "$target" ]; then
    mv "$target" "$old"
fi
mv "$stage" "$target"
stage=""
rm -rf "$old"
trap - EXIT INT TERM
echo "installed $target (ork: $ork_path)"
