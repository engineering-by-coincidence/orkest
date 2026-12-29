#!/bin/sh
# The release archive puts this installer beside the compiled ork.
set -eu
cd "$(dirname "$0")"
bin=${HOME:?}/.local/bin
dest=$bin/ork
version=$(./ork --version)
case "$version" in
  'ork '*) ;;
  *) echo "Cannot identify the bundled ork." >&2; exit 1 ;;
esac
if [ -L "$dest" ] || { [ -e "$dest" ] && [ ! -f "$dest" ]; }; then
  echo "Leaving $dest alone because it is a symlink or special file." >&2
  exit 1
fi
if [ -f "$dest" ]; then
  case "$("$dest" --version 2>/dev/null || true)" in
    'ork '*) ;;
    *) echo "Another program already owns $dest." >&2; exit 1 ;;
  esac
fi

mkdir -p "$bin"
staged=$(mktemp "$bin/.ork.XXXXXXXX")
trap 'rm -f "$staged"' EXIT
install -m 755 ./ork "$staged"
mv -f "$staged" "$dest"
echo "Installed $version at $dest"
case ":${PATH}:" in
  *:"$bin":*) ;;
  *) echo 'Add export PATH="$HOME/.local/bin:$PATH" to your shell configuration.' ;;
esac
export PATH="$bin:$PATH"
result=0
"$dest" setup || result=$?
if [ -d "${HERDR_APP_HOME:-$HOME/.config/herdr-app}" ]; then
  sh adapters/herdr/install.sh --ork "$dest"
else
  echo 'After opening Herdr Desktop once, run this installer again to add the panel.'
fi
exit "$result"
