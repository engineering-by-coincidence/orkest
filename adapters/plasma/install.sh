#!/bin/sh
# Installs the Plasma 6 widget ork.quota into ~/.local/share/plasma/plasmoids/ork.quota.
set -eu

here="$(cd "$(dirname "$0")" && pwd -P)"
mode="install"
ork_arg=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --check) [ "$mode" = "install" ] || { echo "install.sh: conflicting options" >&2; exit 2; }; mode="check"; shift ;;
        --remove) [ "$mode" = "install" ] || { echo "install.sh: conflicting options" >&2; exit 2; }; mode="remove"; shift ;;
        --ork) [ "$#" -ge 2 ] || { echo "install.sh: --ork needs a path" >&2; exit 2; }; ork_arg="$2"; shift 2 ;;
        --ork=*) ork_arg="${1#--ork=}"; shift ;;
        -h|--help) echo "usage: install.sh [--ork <path>] [--check] [--remove]"; exit 0 ;;
        *) echo "install.sh: unknown option: $1" >&2; exit 2 ;;
    esac
done

target="${XDG_DATA_HOME:-$HOME/.local/share}/plasma/plasmoids/ork.quota"
if [ "$mode" = "remove" ]; then
    if [ -e "$target" ] || [ -L "$target" ]; then rm -rf "$target"; echo "removed $target"; fi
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

ork_path="$(resolve_ork "$ork_arg")"
qml_esc="$(printf '%s' "$ork_path" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')"
render_qml() {
    awk -v cmd="$qml_esc" '$0 ~ /readonly property string orkCommand:/ { print "    readonly property string orkCommand: \"" cmd "\""; next } { print }' "$here/contents/ui/main.qml"
}

is_current() {
    [ -f "$target/metadata.json" ] && [ -f "$target/contents/ui/quota.js" ] && [ -f "$target/contents/ui/main.qml" ] || return 1
    cmp -s "$here/metadata.json" "$target/metadata.json" && cmp -s "$here/contents/ui/quota.js" "$target/contents/ui/quota.js" || return 1
    tmp_qml="$(mktemp "${TMPDIR:-/tmp}/ork-plasma-qml.XXXXXX")"
    render_qml > "$tmp_qml"; same=0; cmp -s "$tmp_qml" "$target/contents/ui/main.qml" && same=1; rm -f "$tmp_qml"
    [ "$same" = 1 ]
}

if [ "$mode" = "check" ]; then
    is_current && echo "up to date: $target (ork: $ork_path)" || echo "would install $target (ork: $ork_path)"
    exit 0
fi
is_current && { echo "unchanged: $target"; exit 0; }

mkdir -p "$(dirname "$target")"
stage="$(mktemp -d "$(dirname "$target")/.ork.quota.XXXXXX")"
trap 'rm -rf "$stage"' EXIT INT TERM
mkdir -p "$stage/contents/ui"
cp "$here/metadata.json" "$stage/metadata.json"
cp "$here/contents/ui/quota.js" "$stage/contents/ui/quota.js"
render_qml > "$stage/contents/ui/main.qml"
chmod -R u+rwX,go+rX "$stage"
rm -rf "$target" && mv "$stage" "$target"
trap - EXIT INT TERM
echo "installed $target (ork: $ork_path)"
