#!/bin/sh
# Headless tests for adapters/macos: installer modes and every menu/title rendering rule.
set -eu

here="$(cd "$(dirname "$0")/.." && pwd -P)"
raw_tmp="$(mktemp -d "${TMPDIR:-/tmp}/ork-macos-test.XXXXXX")"
tmp="$(cd "$raw_tmp" && pwd -P)"

cleanup_tmp() {
    rm -rf "$tmp"
}
trap cleanup_tmp EXIT INT TERM

export ORK_SWIFT_MODULE_CACHE="${ORK_SWIFT_MODULE_CACHE:-${TMPDIR:-/tmp}/ork-quota-module-cache-$(id -u)}"
export HOME="$tmp/home"
export TMPDIR="$tmp/tmp"
mkdir -p "$HOME/Applications/Other.app" "$HOME/Library/LaunchAgents" "$TMPDIR" "$tmp/bin" "$tmp/no-xcode"
printf 'keep\n' > "$HOME/Applications/Other.app/sentinel"
printf 'keep\n' > "$HOME/Library/LaunchAgents/other.agent.plist"

printf '#!/bin/sh\nexit 1\n' > "$tmp/no-xcode/xcrun"
cat > "$tmp/bin/launchctl" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$tmp/launchctl.log"
[ "\$1" = "print" ] && [ ! -e "$tmp/stays" ] && exit 113 || exit 0
EOF
cat > "$tmp/bin/codesign" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >> "$tmp/codesign.log"
EOF
cat > "$tmp/bin/ork" <<EOF
#!/bin/sh
if [ "\$1" != "quota" ] || [ "\$2" != "--json" ]; then
    echo "bad args: \$*" >&2
    exit 2
fi
if ! mkdir "$tmp/ork-inflight.lock" 2>/dev/null; then
    echo "concurrent ork run" >&2
    exit 3
fi
release_lock() {
    rmdir "$tmp/ork-inflight.lock" 2>/dev/null || true
}
trap release_lock EXIT
printf '%s\n' "\$*" >> "$tmp/ork-calls.log"
sleep 0.05
cat "\${ORK_FIXTURE:?}"
EOF
chmod +x "$tmp/no-xcode/xcrun" "$tmp/bin/launchctl" "$tmp/bin/codesign" "$tmp/bin/ork"
export PATH="$tmp/bin:$PATH"

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

assert_has() {
    printf '%s\n' "$1" | grep -F -- "$2" >/dev/null || fail "expected '$2' in:\n$1"
}

assert_lacks() {
    if printf '%s\n' "$1" | grep -F -- "$2" >/dev/null; then
        fail "unexpected '$2' in:\n$1"
    fi
}

png_width() {
    signature="$(od -An -tx1 -N8 "$1" | tr -d ' \n')"
    [ "$signature" = "89504e470d0a1a0a" ] || fail "invalid PNG signature in $1: $signature"
    od -An -tu1 -j16 -N4 "$1" | awk 'NR == 1 { print ($1 * 16777216) + ($2 * 65536) + ($3 * 256) + $4 }'
}

# 1. Missing Xcode command line tools gives a clear error; --check before install changes nothing.
if PATH="$tmp/no-xcode:$PATH" sh "$here/install.sh" --check --ork "$tmp/bin/ork" >"$tmp/no-xcrun.out" 2>&1; then
    fail "install.sh should fail without xcrun"
fi
assert_has "$(cat "$tmp/no-xcrun.out")" "Xcode command line tools"
assert_has "$(sh "$here/install.sh" --check)" "would build"
if [ -e "$HOME/Applications/Ork Quota.app" ] || [ -e "$HOME/Library/LaunchAgents/ork.quota-bar.plist" ] || [ -e "$tmp/codesign.log" ]; then
    fail "--check mutated state"
fi

# 2. Install, skip-rebuild on second run, --check up-to-date and --no-login.
assert_has "$(sh "$here/install.sh")" "built $HOME/Applications/Ork Quota.app"
bin="$HOME/Applications/Ork Quota.app/Contents/MacOS/OrkQuota"
plist="$HOME/Library/LaunchAgents/ork.quota-bar.plist"
[ -x "$bin" ] && [ -f "$plist" ] || fail "install artifacts missing"
info_contents="$(cat "$HOME/Applications/Ork Quota.app/Contents/Info.plist")"
assert_has "$info_contents" "<string>ork.quota-bar</string>"
assert_has "$info_contents" "<string>$tmp/bin/ork</string>"
assert_has "$(cat "$tmp/launchctl.log")" "bootstrap"
[ "$(wc -l < "$tmp/codesign.log" | tr -d ' ')" = "1" ] || fail "expected 1 codesign call"
assert_has "$(sh "$here/install.sh")" "not rebuilt"
[ "$(wc -l < "$tmp/codesign.log" | tr -d ' ')" = "1" ] || fail "rebuilt unchanged app"
assert_has "$(sh "$here/install.sh" --check)" "up to date"
rm -f "$plist"
sh "$here/install.sh" --no-login >/dev/null
[ ! -e "$plist" ] || fail "--no-login wrote plist"
sh "$here/install.sh" >/dev/null
[ -f "$plist" ] || fail "login install did not restore plist"

now="$(date +%s)"
in_2h=$((now + 7230))
in_20h=$((now + 72030))
in_28h=$((now + 100800))
in_3d=$((now + 259230))
in_5d=$((now + 432030))
in_39d=$((now + 3369900))
ago_5m=$((now - 300))
ago_1m=$((now - 60))
skull="$(printf '\342\230\240\357\270\216')"

# 3. Usual numbers across harnesses + all three title styles + collapsed sections.
cat > "$tmp/usual.json" <<EOF
{"accounts": [
  {"harness": "claude-code", "account": "/h/.claude", "name": "Claude Code", "plan": null, "read": $now,
   "problem": null, "credits": null, "banked_resets": null, "pools": [
     {"name": null, "windows": [
       {"name": "5h", "minutes": 300, "left": 76.4, "resets": $in_2h, "pace": null},
       {"name": "weekly", "minutes": 10080, "left": 64.0, "resets": $in_3d, "pace": 21.0}]},
     {"name": "Opus", "windows": [{"name": "weekly", "minutes": 10080, "left": 82.0, "resets": $in_3d, "pace": 39.0}]}]},
  {"harness": "claude-code", "account": "/h/.claude-work", "name": "Claude Code work", "plan": null, "read": $now,
   "problem": null, "credits": null, "banked_resets": null, "pools": [{"name": null, "windows": [
     {"name": "5h", "minutes": 300, "left": 40.0, "resets": $in_2h, "pace": null},
     {"name": "weekly", "minutes": 10080, "left": 18.0, "resets": $in_5d, "pace": -14.0}]}]},
  {"harness": "codex", "account": "/h/.codex", "name": "Codex", "plan": "pro", "read": $now,
   "problem": null, "banked_resets": 2,
   "pools": [{"name": null, "windows": [{"name": "weekly", "minutes": 10080, "left": 55.0, "resets": $in_5d, "pace": 5.0}]}],
   "credits": {"left": 123.25, "spent": null, "spent_month": null, "currency": null, "unlimited": false, "resets": null, "parts": []}},
  {"harness": "antigravity", "account": "/h/.gemini", "name": "Antigravity", "plan": null, "read": $now,
   "problem": null, "credits": null, "banked_resets": null, "pools": [
     {"name": "Gemini Models", "windows": [
       {"name": "weekly", "minutes": 10080, "left": 65.0, "resets": $in_3d, "pace": 22.0},
       {"name": "5h", "minutes": 300, "left": 90.0, "resets": $in_2h, "pace": null}]},
     {"name": "Claude & GPT-OSS", "windows": [
       {"name": "5h", "minutes": 300, "left": 100.0, "resets": $in_2h, "pace": null},
       {"name": "weekly", "minutes": 10080, "left": 27.0, "resets": $in_28h, "pace": 15.0}]}]},
  {"harness": "opencode", "account": "/h/.local/share/opencode", "name": "OpenRouter", "plan": null, "read": $now,
   "problem": null, "pools": [], "banked_resets": null,
   "credits": {"left": 37.75, "spent": 12.25, "spent_month": 3.4, "currency": "USD", "unlimited": false, "resets": null, "parts": []}},
  {"harness": "kiro", "account": "/h/.kiro", "name": "Kiro", "plan": "Pro", "read": $now,
   "problem": null, "pools": [], "banked_resets": null,
   "credits": {"left": 117.5, "spent": null, "spent_month": null, "currency": null, "unlimited": false, "resets": $in_5d,
     "parts": [
       {"name": "Used trial", "left": 0.0, "expires": $in_5d},
       {"name": "Seasonal bonus", "left": 99.5, "expires": $in_39d},
       {"name": "Monthly plan", "left": 18.0, "expires": null}]}}
]}
EOF
export ORK_FIXTURE="$tmp/usual.json"
menu_out="$("$bin" --dump-menu)"
expected_title="TITLE: CD 76·64 3d · CW 40·18 5d · CX 55 5d · AG G90·65 3d C100·27 1d⏳ · OR \$37.75 · KI 117.5 credits"
assert_has "$menu_out" "$expected_title"
assert_has "$menu_out" "▾ Codex  pro"
assert_has "$menu_out" "Banked resets       2 available"
assert_has "$menu_out" "Gemini 5-hour"
assert_has "$menu_out" "Credit balance      \$37.75 left"
assert_has "$menu_out" "Spent               \$3.40 this month · \$12.25 total"
assert_has "$menu_out" "Credit balance      117.5 🪙 left · resets"
assert_has "$menu_out" "Seasonal bonus: 99.50 left · expires in 39d"
assert_has "$menu_out" "Monthly plan: 18.00 left"
assert_lacks "$menu_out" "Used trial"
assert_has "$menu_out" "1  Antigravity · Claude & GPT"
assert_has "$menu_out" "spend freely"
assert_has "$menu_out" "using faster than even pace"

collapsed_out="$("$bin" --dump-menu --collapse all)"
assert_has "$collapsed_out" "▸ Claude Code   5h 76% · wk 64% · Opus wk 82%"
assert_has "$collapsed_out" "▸ Where to spend next   1  Antigravity · Claude & GPT"

assert_has "$("$bin" --render-title "$tmp/full.png")" "TITLE: CD 76·64 3d"
compact_out="$("$bin" --render-title "$tmp/compact.png" --compact)"
assert_has "$compact_out" "TITLE: CD 64 CW 18 CX 55 AG 65·27⏳ OR \$37.75 KI 117.5 credits"
assert_has "$("$bin" --render-title "$tmp/icon.png" --icon --light)" "TITLE: icon(CD,CW,CX,AG,OR,KI)"
width_full="$(png_width "$tmp/full.png")"
width_compact="$(png_width "$tmp/compact.png")"
width_icon="$(png_width "$tmp/icon.png")"
[ "$width_full" -gt "$width_compact" ] && [ "$width_compact" -gt "$width_icon" ] || fail "bad PNG widths"

# 4. Used-up window: skull, blocks shorter window, and Codex falls back to credits.
cat > "$tmp/used-up.json" <<EOF
{"accounts": [
  {"harness": "claude-code", "account": "/h/.claude", "name": "Claude Code", "plan": null, "read": $now,
   "problem": null, "credits": null, "pools": [{"name": null, "windows": [
     {"name": "5h", "minutes": 300, "left": 80.0, "resets": $in_2h, "pace": null},
     {"name": "weekly", "minutes": 10080, "left": 0.0, "resets": $in_3d, "pace": -50.0}]}]},
  {"harness": "codex", "account": "/h/.codex", "name": "Codex", "plan": "pro", "read": $now, "problem": null,
   "pools": [{"name": null, "windows": [{"name": "weekly", "minutes": 10080, "left": 0.0, "resets": $in_20h, "pace": -80.0}]}],
   "credits": {"left": 42.5, "currency": null, "unlimited": false, "resets": null}}
]}
EOF
used_out="$(ORK_FIXTURE="$tmp/used-up.json" "$bin" --dump-menu)"
assert_has "$used_out" "TITLE: CL ${skull}3d · CX 42.5 credits 20h"
assert_has "$used_out" "unusable until the wk limit resets"
assert_has "$used_out" "on credits"

# 5. Passed reset: waits for new numbers, NOT used up, does not block shorter window.
cat > "$tmp/passed.json" <<EOF
{"accounts": [{
  "harness": "claude-code", "account": "/h/.claude", "name": "Claude Code", "plan": null, "read": $ago_5m,
  "problem": null, "credits": null, "pools": [{"name": null, "windows": [
    {"name": "5h", "minutes": 300, "left": 50.0, "resets": $in_2h, "pace": null},
    {"name": "weekly", "minutes": 10080, "left": 0.0, "resets": $ago_1m, "pace": -90.0}]}]
}]}
EOF
passed_out="$(ORK_FIXTURE="$tmp/passed.json" "$bin" --dump-menu)"
assert_has "$passed_out" "TITLE: CL 50·0 now"
assert_lacks "$passed_out" "$skull"
assert_has "$passed_out" "rollover due; awaiting refresh"
assert_lacks "$passed_out" "unusable until"

# 6. Account with a problem: keeps old numbers marked stale, or '?' when unread.
cat > "$tmp/problem.json" <<EOF
{"accounts": [
  {"harness": "claude-code", "account": "/h/.claude", "name": "Claude Code", "plan": null, "read": $ago_5m,
   "problem": "offline", "credits": null, "pools": [
     {"name": null, "windows": [{"name": "weekly", "minutes": 10080, "left": 72.0, "resets": $in_3d, "pace": 10.0}]}]},
  {"harness": "codex", "account": "/h/.codex", "name": "Codex", "plan": null, "read": null,
   "problem": "sign in with codex", "pools": [], "credits": null}
]}
EOF
prob_out="$(ORK_FIXTURE="$tmp/problem.json" "$bin" --dump-menu)"
assert_has "$prob_out" "TITLE: CL 72 3d! · CX ?"
assert_has "$prob_out" "⚠ offline, showing data from 5m ago"
assert_has "$prob_out" "⚠ sign in with codex"
assert_has "$prob_out" "· stale"

# 7. Empty accounts, invalid JSON, missing program and hanging program.
printf '{"accounts":[]}\n' > "$tmp/empty.json"
empty_out="$(ORK_FIXTURE="$tmp/empty.json" "$bin" --dump-menu)"
assert_has "$empty_out" "TITLE: AI –"
assert_has "$empty_out" "No accounts found"

printf 'not json\n' > "$tmp/bad.txt"
bad_out="$(ORK_FIXTURE="$tmp/bad.txt" "$bin" --dump-menu)"
assert_has "$bad_out" "TITLE: AI ⚠"
assert_has "$bad_out" "could not parse ork quota output"

miss_out="$(ORK_COMMAND="$tmp/no-such-ork" "$bin" --dump-menu)"
assert_has "$miss_out" "TITLE: AI ⚠"
assert_has "$miss_out" "cannot run"

printf '#!/bin/sh\nsleep 30\n' > "$tmp/bin/hang-ork"
chmod +x "$tmp/bin/hang-ork"
hang_out="$(ORK_COMMAND="$tmp/bin/hang-ork" ORK_QUOTA_TIMEOUT=1 "$bin" --dump-menu)"
assert_has "$hang_out" "TITLE: AI ⚠"
assert_has "$hang_out" "ork did not finish within 1s"

# 8. Startup sequence (--cached -> due -> --refresh), single-flight lock, Herdr visibility and menu-open age rules.
rm -f "$tmp/ork-calls.log"
ORK_FIXTURE="$tmp/usual.json" "$bin" --self-test || fail "--self-test failed"
expected_calls="$(printf 'quota --json --cached\nquota --json\nquota --json --refresh')"
[ "$(cat "$tmp/ork-calls.log")" = "$expected_calls" ] || fail "bad call log:\n$(cat "$tmp/ork-calls.log")"

# 9. --remove cleans up Ork Quota and leaves sibling apps untouched.
assert_has "$(sh "$here/install.sh" --remove)" "removed"
[ ! -e "$HOME/Applications/Ork Quota.app" ] && [ ! -e "$plist" ] || fail "--remove left files"
[ -f "$HOME/Applications/Other.app/sentinel" ] && [ -f "$HOME/Library/LaunchAgents/other.agent.plist" ] || fail "touched sibling files"

# 10. Refuses symlinks and foreign bundle identifiers / labels on install, --check and --remove.
app_dir="$HOME/Applications/Ork Quota.app"
ln -s "$HOME/Applications/Other.app" "$app_dir"
for flag in "" "--check" "--remove"; do
    if sh "$here/install.sh" $flag >"$tmp/refuse.out" 2>&1; then
        fail "accepted symlink app ($flag)"
    fi
    assert_has "$(cat "$tmp/refuse.out")" "symbolic link"
    [ -L "$app_dir" ] && [ -f "$HOME/Applications/Other.app/sentinel" ] || fail "mutated symlink app ($flag)"
done
rm "$app_dir"

mkdir -p "$app_dir/Contents"
cat > "$app_dir/Contents/Info.plist" <<'EOF'
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key>
  <string>orkXquota-bar</string>
</dict></plist>
EOF
for flag in "" "--check" "--remove"; do
    if sh "$here/install.sh" $flag >"$tmp/refuse.out" 2>&1; then
        fail "accepted foreign app ($flag)"
    fi
    assert_has "$(cat "$tmp/refuse.out")" "bundle identifier"
    [ -f "$app_dir/Contents/Info.plist" ] || fail "deleted foreign app ($flag)"
done
rm -rf "$app_dir"

ln -s "$HOME/Library/LaunchAgents/other.agent.plist" "$plist"
for flag in "" "--check" "--remove"; do
    if sh "$here/install.sh" $flag >"$tmp/refuse.out" 2>&1; then
        fail "accepted symlink plist ($flag)"
    fi
    assert_has "$(cat "$tmp/refuse.out")" "symbolic link"
    [ -L "$plist" ] && [ ! -e "$app_dir" ] && [ -f "$HOME/Library/LaunchAgents/other.agent.plist" ] || fail "mutated symlink plist ($flag)"
done
rm "$plist"

sh "$here/install.sh" --no-login >/dev/null
cat > "$plist" <<'EOF'
<plist version="1.0"><dict>
  <key>Label</key><string>orkXquota-bar</string>
</dict></plist>
EOF
for flag in "" "--check" "--remove"; do
    if sh "$here/install.sh" $flag >"$tmp/refuse.out" 2>&1; then
        fail "accepted foreign plist ($flag)"
    fi
    assert_has "$(cat "$tmp/refuse.out")" "label"
    [ -d "$app_dir" ] && [ -f "$plist" ] || fail "mutated state when plist foreign ($flag)"
done
rm -f "$plist"
assert_has "$(sh "$here/install.sh" --remove)" "removed $app_dir"
[ ! -e "$app_dir" ] || fail "failed to remove standalone app"

cat > "$plist" <<'EOF'
<plist version="1.0"><dict>
  <key>Label</key><string>ork.quota-bar</string>
</dict></plist>
EOF
assert_has "$(sh "$here/install.sh" --remove)" "removed $plist"
[ ! -e "$plist" ] || fail "failed to remove standalone plist"

# 11. A service that does not end keeps its files.
sh "$here/install.sh" >/dev/null
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/sleep"
chmod +x "$tmp/bin/sleep"
touch "$tmp/stays"
if sh "$here/install.sh" --remove >"$tmp/refuse.out" 2>&1; then
    fail "removed an app that is still running"
fi
assert_has "$(cat "$tmp/refuse.out")" "does not end"
[ -d "$app_dir" ] && [ -f "$plist" ] || fail "removed files of a running app"
rm "$tmp/stays"
assert_has "$(sh "$here/install.sh" --remove)" "removed $app_dir"

echo "macos adapter tests: ok"
