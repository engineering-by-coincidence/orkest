// Resume the exact native conversation in its pane, setting `ork.session` immediately.
import { Button } from "gpui-base";
import { div } from "gpui-kit";
import { checking, exec, focused, hc, notify, panes, run, setShared, shared, terminals, window } from "herdr";

import { buildLaunchArgv, canonicalHarness } from "./identity.js";
import { confirmedPanes, publishShell, resumed } from "./restored.js";

// When a launch began, by machine, harness and session. A pane that closes can cancel a launch, so an entry
// only counts for a while.
const LAUNCH_MS = 30_000;
const LAUNCHES = "ork.resuming";
function pending() {
  const now = Date.now();
  return Object.fromEntries(Object.entries(shared(LAUNCHES) || {}).filter(([, at]) => at <= now && now - at < LAUNCH_MS));
}
const ADDRESS = /^(?:([\w][\w.-]*)\/)?(t[\da-z]+)$/u;

function isLaunching(target) {
  return Boolean(pending()[target.key]);
}

export function resumeArgs(harness, session) {
  if (typeof session !== "string") return null;
  const key = canonicalHarness(harness);
  if (key === "opencode" && /^ses_[\da-z]{1,76}$/iu.test(session)) {
    return ["opencode", "--session", session];
  }
  if (!/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/iu.test(session)) return null;
  if (key === "codex") return ["codex", "--no-daemon", "resume", session];
  if (key === "claude-code") return [...buildLaunchArgv(key), "--resume", session];
  if (key === "antigravity") return ["agy", "--conversation", session];
  return null;
}

function matches(term, machine, session, harness) {
  const address = ADDRESS.exec(term.address);
  if (!address || address[1] !== machine || (term.machine && term.machine !== machine)) return false;
  const labels = term.labels || {};
  const app = labels["ork.harness"] || term.report?.app || (term.program?.agent && term.program.key);
  return term.state === "live" && !labels["ork.run"] && labels["ork.session"] === session &&
    canonicalHarness(app) === harness && (!term.report?.app || canonicalHarness(term.report.app) === harness);
}

export function resumeTarget(pane, list) {
  if (!pane?.program?.shell || pane.status || pane.program.agent || pane.checkingResume) return null;
  const term = list.find((item) => item.address === pane.terminal);
  if (!term || term.status || term.program?.agent || term.state !== "live") return null;
  const match = ADDRESS.exec(term.address);
  const cwd = term.cwd || pane.cwd;
  if (!match || (term.machine && term.machine !== match[1]) || typeof cwd !== "string" || !cwd.startsWith("/")) return null;
  const [, machine, parent] = match;
  const labels = term.labels || {};
  const session = labels["ork.session"];
  const harness = canonicalHarness(labels["ork.harness"]);
  const args = resumeArgs(harness, session);
  const pid = term.foreground?.pid || term.pid;
  if (!args || labels["ork.run"] || !Number.isSafeInteger(pid) || pid <= 0) return null;
  const name = String(labels["ork.name"] || "").split("-", 1)[0] || args[0];
  const existing = list.filter(
    (other) =>
      other.address !== term.address && matches(other, machine, session, harness) &&
      (other.parent === term.address || other.program?.agent || other.status ||
        (other.program?.shell && confirmedPanes().some((p) => p.terminal === other.address && p.resumed))),
  );
  if (existing.length > 1) return null;
  return {
    pane: pane.pane,
    terminal: term.address,
    pid, app: args[0],
    created: term.created_ms,
    machine,
    harness,
    key: JSON.stringify([machine, harness, session]),
    session,
    name,
    cwd,
    task: labels["ork.focus"],
    existing: existing[0]?.address,
    args: [
      "run", "--json", "--bg", "--rm", "--no-notify",
      ...(machine ? ["--on", machine] : []),
      "--parent", parent, "--cwd", cwd,
      "--label", "ork.session=" + session, "--label", "ork.harness=" + harness, "--", ...args,
    ],
  };
}

// A restored shell without job control can own the foreground group while it
// waits for an agent. Check the direct child on that machine. Return only a bit.
const PROBE = String.raw`
  children=$(pgrep -P "$1" -x "$3") || {
    [ "$?" = 1 ] || exit 1
    shell=$(ps -p "$1" -o comm=) || exit 1
    case "$shell" in bash|sh|zsh|fish|dash|ksh|nu|*/bash|*/sh|*/zsh|*/fish|*/dash|*/ksh|*/nu) ;; *) exit 1 ;; esac
    # Wrappers, startup and unrecognized agents are not evidence of an empty shell.
    pgrep -P "$1" . >/dev/null && exit 1
    [ "$?" = 1 ] || exit 1
    echo 0; exit
  }
  # Codex can switch conversation without changing its launch arguments.
  if [ -n "$4" ]; then
    for child in $children; do
      if [ "$child" = "$4" ]; then echo 1; exit; fi
    done
  fi
  table=$(ps -ww -p "$(echo "$children" | paste -sd, -)" -o ppid= -o comm= -o args=) || exit 1
  printf '%s\n' "$table" | awk -v parent="$1" -v id="$2" -v app="$3" '
    function base(s) { sub(/^.*\//, "", s); return s }
    $1 != parent || base($2) != app || base($3) != app { next }
    app == "codex" {
      if (($4 == "resume" && $5 == id) || ($4 == "--no-daemon" && $5 == "resume" && $6 == id)) found=1
    }
    app == "claude" && !/ --fork-session( |$)/ {
      if (($4 == "--resume" && $5 == id) || ($4 == "--settings" && $5 == "{}" && $6 == "--resume" && $7 == id)) found=1
    }
    app == "agy" && $4 == "--conversation" && $5 == id { found=1 }
    app == "opencode" && $4 == "--session" && $5 == id { found=1 }
    END { if (found) print 1; else exit 1 }'
`;

async function running(target, display = false) {
  const peer = display && !target.machine && target.app === "codex" && shared("ork.telemetry")?.agentsBySession?.[target.session];
  const pid = peer?.harness === "codex" && Number.isSafeInteger(peer.process) && peer.process > 0 ? String(peer.process) : "";
  const result = await exec("/bin/sh", ["-c", PROBE, "ork", String(target.pid), target.session, target.app, ...(pid ? [pid] : [])],
    { on: target.machine || null, timeout: 2500 }).catch(() => null);
  const flag = result?.stdout?.trim();
  return result?.code === 0 && /^[01]$/.test(flag) ? flag === "1" : null;
}

export function stopShellCheck(view) {
  view.shellCheck?.timer.cancel();
  view.shellCheck = null;
}

// The app only mounts pane headers in the active tab. Check the rest on the roster's clock.
export async function refreshBackground() {
  if (checking() || !window()?.visible) return;
  const active = focused()?.tab;
  const list = terminals();
  for (const pane of panes()) {
    if (pane.tab === active || !pane.program?.shell) continue;
    const target = resumeTarget(pane, list);
    if (!target) continue;
    const live = await running(target, true);
    if (current(target)) publishShell(target, live);
  }
}

export function checkShell(view, cx, pane, list) {
  const target = cx && !checking() && pane?.program?.shell && resumeTarget(pane, list);
  const key = target
    ? JSON.stringify([target.key, target.terminal, target.pid, target.created, target.cwd, target.existing]) : null;
  if (view.shellCheck?.key !== key && view.shellCheck) stopShellCheck(view);
  if (!key) return pane;
  if (!view.shellCheck) {
    const check = { key, busy: false };
    const refresh = (ctx) => {
      if (check.busy || window()?.visible === false) return;
      check.busy = true;
      ctx.spawn(async (asyncCx) => {
        const live = await running(target, true);
        check.busy = false;
        if (view.shellCheck !== check || !current(target)) return;
        publishShell(target, live);
        if (check.live === live) return;
        check.live = live;
        asyncCx.notify();
      });
    };
    check.timer = cx.timer.every(6000, refresh);
    view.shellCheck = check;
    refresh(cx);
  }
  if (!view.shellCheck.live) return { ...pane, checkingResume: view.shellCheck.live !== false };
  return resumed(pane, target.harness);
}

function current(target) {
  const source = panes().find((pane) => pane.pane === target.pane);
  const focus = focused();
  if (focus?.pane === target.pane && focus.shown && focus.shown !== target.terminal) return null;
  const next = resumeTarget(source, terminals());
  return next?.terminal === target.terminal &&
    next.key === target.key && next.pid === target.pid && next.created === target.created &&
    next.cwd === target.cwd && next.existing === target.existing
    ? next
    : null;
}

export async function resumeInPane(target, cx) {
  if (isLaunching(target)) return;
  const next = current(target);
  if (!next) {
    notify({ title: "The terminal has changed", level: "warning" });
    return;
  }
  const started = Date.now();
  setShared(LAUNCHES, { ...pending(), [next.key]: started });
  let awaitingChild = false;
  cx.notify();
  try {
    const live = await running(next);
    if (live !== false || !current(next) || pending()[next.key] !== started) {
      notify({ title: live ? "Already running in this pane" : "Couldn’t verify the session. Try again.", level: "warning" });
      return;
    }
    // A restored shell can already own the session even if another tab also matches.
    if (next.existing) {
      const visible = panes().find((pane) => pane.terminal === next.existing);
      if (visible) run("pane.focus", { pane: visible.pane });
      else run("terminal.show", { pane: next.pane, terminal: next.existing });
      return;
    }
    const result = await hc(next.args);
    if (result.code !== 0) throw new Error("Launch failed");
    awaitingChild = true;
    const { address } = JSON.parse(result.stdout);
    if (!address || address === next.terminal) throw new Error("Missing child");
    for (let attempt = 0; attempt < 20; attempt++) {
      const child = terminals().find((item) => item.address === address);
      if (child?.parent === next.terminal && matches(child, next.machine, next.session, next.harness)) break;
      if (attempt === 19 || child?.state === "finished") throw new Error("Session unavailable");
      await cx.sleep(100);
    }
    awaitingChild = false;
    if (current({ ...next, existing: address })) run("terminal.show", { pane: next.pane, terminal: address });
    else {
      notify({
        title: "Session opened",
        action: { name: "agent.focus", args: { terminal: address } },
      });
    }
  } catch {
    notify({
      title: awaitingChild ? "Waiting for the session to appear" : "Couldn’t resume " + next.name,
      body: "Check the connection, folder and agent installation.",
      level: "error",
    });
  } finally {
    const active = pending();
    if (!awaitingChild && active[next.key] === started) {
      delete active[next.key];
      setShared(LAUNCHES, active);
    }
    cx.notify();
  }
}

export function resumeButton(target, t) {
  const isBusy = isLaunching(target);
  const label = isBusy ? (target.existing ? "Checking…" : "Resuming…") : (target.existing ? "Show " : "Resume ") + target.name;
  return Button.new("resume-" + target.pane)
    .tab_stop(true)
    .flex_none()
    .flex()
    .items_center()
    .h(24)
    .px(8)
    .rounded(5)
    .border_1()
    .border_color(t.border)
    .text_color(t.accent)
    .font_medium()
    .cursor_pointer()
    .accessibility_label(label)
    .tooltip([label, target.task, target.cwd, target.session].filter(Boolean).join("\n"))
    .hover((style) => style.bg(t.hover).text_color(t.foreground))
    .focus((style) => style.border_color(t.accent))
    .on_mouse_down("left", (_event, cx) => cx.stop_propagation())
    .on_click((_event, cx) => {
      cx.stop_propagation();
      if (!isBusy) cx.spawn((asyncCx) => resumeInPane(target, asyncCx));
    })
    .child(div().max_w(180).truncate().child(label));
}
