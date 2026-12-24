#!/bin/sh
# Install, update, check, or remove the ork plugin for Herdr Desktop.
# Pure POSIX sh; never touches settings.json, keys.json, or programs.json,
# and follows no symbolic link inside Herdr's home.

set -eu

usage() {
  cat <<'EOF'
Usage: install.sh [--check] [--remove] [--ork <path>]

Options:
  --check       Report what would change without writing anything.
  --remove      Remove files written by install.sh that have not been changed.
  --ork <path>  Path to the ork binary (default: ork on PATH).
  -h, --help    Show this help message.
EOF
}

MODE="install"
CHECK=0
ORK_ARG=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --check)
      CHECK=1
      shift
      ;;
    --remove)
      MODE="remove"
      shift
      ;;
    --ork)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        echo "error: --ork requires a path" >&2
        exit 2
      fi
      ORK_ARG="$2"
      shift 2
      ;;
    --ork=*)
      ORK_ARG="${1#--ork=}"
      if [ -z "$ORK_ARG" ]; then
        echo "error: --ork requires a path" >&2
        exit 2
      fi
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ -n "${HERDR_APP_HOME:-}" ]; then
  HERDR_HOME="$HERDR_APP_HOME"
else
  if [ -z "${HOME:-}" ]; then
    echo "error: HOME is not set and HERDR_APP_HOME was not given" >&2
    exit 1
  fi
  HERDR_HOME="$HOME/.config/herdr-app"
fi
HERDR_HOME="${HERDR_HOME%/}"
if [ -z "$HERDR_HOME" ]; then
  echo "error: invalid Herdr home path" >&2
  exit 1
fi

if [ -L "$HERDR_HOME" ]; then
  echo "error: refusing symbolic link at Herdr home: $HERDR_HOME" >&2
  exit 1
fi

MANIFEST="$HERDR_HOME/.ork-manifest"
if [ -L "$MANIFEST" ]; then
  echo "error: refusing symbolic link at manifest: $MANIFEST" >&2
  exit 1
fi

file_sum() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print "sha256:" $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print "sha256:" $1}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 -r "$1" | awk '{print "sha256:" $1}'
  else
    cksum "$1" | awk '{print "cksum:" $1 ":" $2}'
  fi
}

resolve_ork_path() {
  candidate="$1"
  if [ -z "$candidate" ]; then
    candidate="ork"
  fi
  case "$candidate" in
    */*)
      if [ ! -f "$candidate" ] || [ ! -x "$candidate" ]; then
        echo "error: ork binary is not an executable file: $candidate" >&2
        exit 1
      fi
      dir=$(CDPATH= cd -- "$(dirname -- "$candidate")" && pwd)
      base=$(basename -- "$candidate")
      printf '%s/%s\n' "${dir%/}" "$base"
      return 0
      ;;
    *)
      old_ifs="$IFS"
      IFS=":"
      found=""
      for entry in ${PATH:-}; do
        [ -z "$entry" ] && entry="."
        if [ -f "$entry/$candidate" ] && [ -x "$entry/$candidate" ]; then
          dir=$(CDPATH= cd -- "$entry" 2>/dev/null && pwd) || continue
          found="${dir%/}/$candidate"
          break
        fi
      done
      IFS="$old_ifs"
      if [ -z "$found" ]; then
        echo "error: could not find '$candidate' on PATH; pass --ork /path/to/ork" >&2
        exit 1
      fi
      printf '%s\n' "$found"
      ;;
  esac
}

# True (0) if any path component inside HERDR_HOME is a symbolic link.
path_has_symlink() {
  rel="$1"
  cur="$HERDR_HOME"
  old_ifs="$IFS"
  IFS="/"
  for part in $rel; do
    [ -z "$part" ] && continue
    cur="$cur/$part"
    if [ -L "$cur" ]; then
      IFS="$old_ifs"
      return 0
    fi
  done
  IFS="$old_ifs"
  return 1
}

ensure_parent_dirs() {
  rel="$1"
  dir_rel=$(dirname -- "$rel")
  [ "$dir_rel" = "." ] && return 0
  if [ ! -d "$HERDR_HOME" ]; then
    mkdir -p -- "$HERDR_HOME"
  fi
  cur="$HERDR_HOME"
  old_ifs="$IFS"
  IFS="/"
  for part in $dir_rel; do
    [ -z "$part" ] && continue
    cur="$cur/$part"
    if [ -L "$cur" ]; then
      IFS="$old_ifs"
      return 1
    fi
    if [ ! -d "$cur" ]; then
      mkdir -- "$cur"
    fi
  done
  IFS="$old_ifs"
  return 0
}

prune_empty_parents() {
  rel="$1"
  dir_rel=$(dirname -- "$rel")
  while [ "$dir_rel" != "." ] && [ -n "$dir_rel" ]; do
    target_dir="$HERDR_HOME/$dir_rel"
    if [ -L "$target_dir" ] || [ ! -d "$target_dir" ]; then
      break
    fi
    rmdir -- "$target_dir" 2>/dev/null || break
    dir_rel=$(dirname -- "$dir_rel")
  done
}

manifest_lookup() {
  mfile="$1"
  key="$2"
  [ -f "$mfile" ] || return 0
  awk -v k="$key" '
    {
      pos = index($0, " ")
      if (pos > 0) {
        sum = substr($0, 1, pos - 1)
        path = substr($0, pos + 1)
        if (path == k) {
          print sum
          exit
        }
      }
    }
  ' "$mfile"
}

WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/ork-herdr-install.XXXXXX")
cleanup() {
  rm -rf -- "$WORK_DIR"
}
trap cleanup EXIT INT TERM

OLD_MANIFEST="$WORK_DIR/old-manifest"
NEW_MANIFEST="$WORK_DIR/new-manifest"
: > "$OLD_MANIFEST"
: > "$NEW_MANIFEST"
if [ -f "$MANIFEST" ]; then
  cp -- "$MANIFEST" "$OLD_MANIFEST"
fi

if [ "$MODE" = "remove" ]; then
  if [ ! -f "$MANIFEST" ]; then
    if [ "$CHECK" -eq 1 ]; then
      echo "nothing installed in $HERDR_HOME"
    fi
    exit 0
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    [ -z "$line" ] && continue
    old_sum="${line%% *}"
    rel="${line#* }"
    dest="$HERDR_HOME/$rel"
    if path_has_symlink "$rel"; then
      echo "keep symlink: $rel"
      printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
    elif [ ! -e "$dest" ]; then
      :
    elif [ ! -f "$dest" ]; then
      echo "keep foreign: $rel"
      printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
    else
      cur_sum=$(file_sum "$dest")
      if [ "$cur_sum" != "$old_sum" ]; then
        echo "keep modified: $rel"
        printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
      elif [ "$CHECK" -eq 1 ]; then
        echo "would remove: $rel"
      else
        rm -f -- "$dest"
        prune_empty_parents "$rel"
        echo "remove: $rel"
      fi
    fi
  done < "$OLD_MANIFEST"

  if [ "$CHECK" -eq 0 ]; then
    if [ -s "$NEW_MANIFEST" ]; then
      cp -- "$NEW_MANIFEST" "$MANIFEST"
    else
      rm -f -- "$MANIFEST"
      rmdir -- "$HERDR_HOME" 2>/dev/null || :
    fi
  fi
  exit 0
fi

ORK_PATH=$(resolve_ork_path "$ORK_ARG")
STAGE="$WORK_DIR/stage"
SHARED_STAGE="$WORK_DIR/shared"
mkdir -p -- "$STAGE" "$SHARED_STAGE"

if [ -d "$SCRIPT_DIR/shared" ]; then
  cp -R -- "$SCRIPT_DIR/shared/." "$SHARED_STAGE/"
fi

if [ -f "$SHARED_STAGE/ork-bin.js" ]; then
  escaped_ork=$(printf '%s' "$ORK_PATH" | sed 's/\\/\\\\/g; s/"/\\"/g')
  awk -v p="$escaped_ork" '
    /^export const ORK_BIN = / {
      print "export const ORK_BIN = \"" p "\";"
      next
    }
    { print }
  ' "$SHARED_STAGE/ork-bin.js" > "$SHARED_STAGE/ork-bin.js.tmp"
  mv -- "$SHARED_STAGE/ork-bin.js.tmp" "$SHARED_STAGE/ork-bin.js"
fi

copy_tree() {
  kind="$1"
  src_root="$SCRIPT_DIR/$kind"
  [ -d "$src_root" ] || return 0
  (
    cd -- "$src_root"
    find . -type f | LC_ALL=C sort
  ) | while IFS= read -r item; do
    rel_item="${item#./}"
    [ -z "$rel_item" ] && continue
    mkdir -p -- "$(dirname -- "$STAGE/$kind/$rel_item")"
    cp -- "$src_root/$rel_item" "$STAGE/$kind/$rel_item"
  done
}

copy_tree "mods"
copy_tree "layouts"
copy_tree "themes"

# Copy shared/*.js modules (and their transitive shared siblings) into each mod that imports ./shared/.
if [ -d "$STAGE/mods" ] && [ -d "$SHARED_STAGE" ]; then
  for mod_dir in "$STAGE/mods"/*; do
    [ -d "$mod_dir" ] || continue
    needed="$WORK_DIR/needed.txt"
    queue="$WORK_DIR/queue.txt"
    : > "$needed"
    : > "$queue"
    for js_file in "$mod_dir"/*.js; do
      [ -f "$js_file" ] || continue
      sed -n 's/.*from "\.\/shared\/\([^"]*\.js\)".*/\1/p' "$js_file" >> "$queue"
    done
    while [ -s "$queue" ]; do
      next_queue="$WORK_DIR/next-queue.txt"
      : > "$next_queue"
      while IFS= read -r sname || [ -n "$sname" ]; do
        [ -z "$sname" ] && continue
        if grep -Fxq -- "$sname" "$needed" 2>/dev/null; then
          continue
        fi
        if [ -f "$SHARED_STAGE/$sname" ]; then
          printf '%s\n' "$sname" >> "$needed"
          sed -n 's/.*from "\.\/\([^"]*\.js\)".*/\1/p' "$SHARED_STAGE/$sname" >> "$next_queue"
        fi
      done < "$queue"
      mv -- "$next_queue" "$queue"
    done
    if [ -s "$needed" ]; then
      mkdir -p -- "$mod_dir/shared"
      LC_ALL=C sort -u "$needed" | while IFS= read -r sname; do
        cp -- "$SHARED_STAGE/$sname" "$mod_dir/shared/$sname"
      done
    fi
  done
fi

STAGED_LIST="$WORK_DIR/staged-list"
(
  cd -- "$STAGE"
  # A running Herdr loads a mod as soon as its main.js is there, and docks it unless its mod.json
  # says otherwise. So mod.json goes first and main.js last.
  {
    find . -type f -name mod.json | LC_ALL=C sort
    find . -type f ! -name mod.json ! -name main.js | LC_ALL=C sort
    find . -type f -name main.js | LC_ALL=C sort
  } | sed 's/^\.\///'
) > "$STAGED_LIST"

# Handle previously written files that are no longer part of the staged plugin.
if [ -s "$OLD_MANIFEST" ]; then
  while IFS= read -r line || [ -n "$line" ]; do
    [ -z "$line" ] && continue
    old_sum="${line%% *}"
    rel="${line#* }"
    if grep -Fxq -- "$rel" "$STAGED_LIST" 2>/dev/null; then
      continue
    fi
    dest="$HERDR_HOME/$rel"
    if path_has_symlink "$rel"; then
      echo "keep symlink: $rel"
      printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
    elif [ ! -e "$dest" ]; then
      :
    elif [ ! -f "$dest" ]; then
      echo "keep foreign: $rel"
    else
      cur_sum=$(file_sum "$dest")
      if [ "$cur_sum" != "$old_sum" ]; then
        echo "keep modified: $rel"
        printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
      elif [ "$CHECK" -eq 1 ]; then
        echo "would remove: $rel"
      else
        rm -f -- "$dest"
        prune_empty_parents "$rel"
        echo "remove: $rel"
      fi
    fi
  done < "$OLD_MANIFEST"
fi

while IFS= read -r rel || [ -n "$rel" ]; do
  [ -z "$rel" ] && continue
  src="$STAGE/$rel"
  dest="$HERDR_HOME/$rel"
  new_sum=$(file_sum "$src")
  old_sum=$(manifest_lookup "$OLD_MANIFEST" "$rel")

  if path_has_symlink "$rel"; then
    echo "keep symlink: $rel"
    if [ -n "$old_sum" ]; then
      printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
    fi
    continue
  fi

  if [ -e "$dest" ]; then
    if [ ! -f "$dest" ]; then
      echo "keep foreign: $rel"
      continue
    fi
    cur_sum=$(file_sum "$dest")
    if [ -z "$old_sum" ]; then
      echo "keep foreign: $rel"
      continue
    fi
    if [ "$cur_sum" != "$old_sum" ]; then
      echo "keep modified: $rel"
      printf '%s %s\n' "$old_sum" "$rel" >> "$NEW_MANIFEST"
      continue
    fi
    if [ "$cur_sum" = "$new_sum" ]; then
      printf '%s %s\n' "$new_sum" "$rel" >> "$NEW_MANIFEST"
      continue
    fi
    if [ "$CHECK" -eq 1 ]; then
      echo "would update: $rel"
    else
      cp -- "$src" "$dest"
      echo "update: $rel"
      printf '%s %s\n' "$new_sum" "$rel" >> "$NEW_MANIFEST"
    fi
  else
    if [ "$CHECK" -eq 1 ]; then
      echo "would install: $rel"
    else
      ensure_parent_dirs "$rel"
      cp -- "$src" "$dest"
      echo "install: $rel"
      printf '%s %s\n' "$new_sum" "$rel" >> "$NEW_MANIFEST"
    fi
  fi
done < "$STAGED_LIST"

if [ "$CHECK" -eq 0 ]; then
  if [ ! -d "$HERDR_HOME" ]; then
    mkdir -p -- "$HERDR_HOME"
  fi
  LC_ALL=C sort -k 2,2 "$NEW_MANIFEST" > "$WORK_DIR/sorted-manifest"
  cp -- "$WORK_DIR/sorted-manifest" "$MANIFEST"
fi
