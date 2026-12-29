#!/bin/sh
# hc exec preserves binary stdout. Keep terminal text in argv on both machines.
set -eu
umask 077
core=$(command -v hc) || core="$HOME/.local/bin/hc"
[ -x "$core" ] || exit 127
machine=$1 folder=$2 name=$3
read_file() {
  "$core" exec --on "$machine" --timeout 15 -- /bin/sh -c '
  set -eu
  case "$2" in
    /*) path=$2 ;;
    "~/"*) path=$HOME/${2#??} ;;
    *) case "$1" in /*) path=$1/$2 ;; *) exit 1 ;; esac ;;
  esac
  [ -f "$path" ] || exit 1
  case "$3" in
    video)
      [ "$(wc -c < "$path")" -le 268435456 ] && [ "$(file -b --mime-type "$path")" = video/mp4 ] || exit 65
      cksum < "$path"
      exit ;;
    chunk) dd bs=4194304 skip="$4" count=1 < "$path" 2>/dev/null; exit ;;
  esac
  [ "$(wc -c < "$path")" -lt 8388608 ] || exit 65
  dd bs=65536 count=128 < "$path" 2>/dev/null
' preview "$folder" "$name" "$@"
}
# A transfer belongs to one dialog. Closing it unlinks the copy, including a chunk in flight.
if [ "$#" -eq 7 ]; then
  [ -f "$4" ] && [ ! -L "$4" ] && [ "$(wc -c < "$4")" -eq "$5" ] || exit 1
  read_file chunk "$(($5 / 4194304))" >> "$4"
  next=$(wc -c < "$4")
  if [ "$next" -eq "$6" ]; then
    [ "$(cksum < "$4" | awk '{print $1}')" = "$7" ] && [ "$(file -b --mime-type "$4")" = video/mp4 ] || exit 65
  else
    [ "$next" -eq "$(($5 + 4194304))" ] && [ "$next" -lt "$6" ] || exit 65
  fi
  printf '%s\n' "$next"
  exit
fi
dir=$(mktemp -d .ork-preview.XXXXXXXXXX)
trap 'rm -f "$dir/data" "$dir/report.html"; rmdir "$dir"' EXIT
case "$name" in
  *.[mM][pP]4)
    info=$(read_file video)
    case "$info" in *[!0-9' ']*) exit 65 ;; esac
    read -r checksum size <<EOF
$info
EOF
    [ "$size" -gt 0 ] && [ "$size" -le 268435456 ] || exit 65
    : > "$dir/video.mp4"
    trap - EXIT
    printf '%s %s %s\n' "$dir/video.mp4" "$size" "$checksum"
    exit ;;
esac
read_file image > "$dir/data"
# A full output buffer may have been truncated by Core.
[ "$(wc -c < "$dir/data")" -lt 8388608 ] || exit 65
export LC_ALL=C
case "$3" in
  *.[hH][tT][mM]|*.[hH][tT][mM][lL])
    # Only the wrapper is opened. Escape the entire report as a single srcdoc attribute.
    {
      cat <<'HTML'
<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;
base-uri 'none'; form-action 'none'">
<title>Orkest · Static preview</title>
<style>body { margin: 0 } iframe { border: 0; width: 100%; height: 100vh; display: block }</style>
HTML
      printf '<iframe sandbox referrerpolicy="no-referrer" title="Static preview" srcdoc="'
      sed 's/&/\&amp;/g; s/"/\&quot;/g; s/</\&lt;/g; s/>/\&gt;/g' "$dir/data"
      printf '"></iframe>\n'
    } > "$dir/report.html"
    rm -f "$dir/data"
    trap - EXIT
    printf '%s\n' "$dir/report.html"
    exit 0 ;;
esac
case "$(file -b --mime-type "$dir/data")" in
  image/png) ext=png ;;
  image/jpeg) ext=jpg ;;
  image/webp) ext=webp ;;
  image/gif) ext=gif ;;
  *) exit 65 ;;
esac
dims=$(file -b "$dir/data" | sed -En 's/^.*[ ,]([0-9]+) *x *([0-9]+)(,.*|$)/\1 \2/p')
mv "$dir/data" "$dir/image.$ext"
trap - EXIT
printf '%s %s\n' "$dir/image.$ext" "$dims"
