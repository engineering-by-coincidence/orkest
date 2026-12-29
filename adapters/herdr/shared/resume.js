// Resume the exact native conversation in its pane, setting `ork.session` immediately.
import { Button } from "gpui-base";
import { div } from "gpui-kit";
import { checking, exec, focused, hc, notify, panes, run, terminals, window } from "herdr";

import { buildLaunchArgv, canonicalHarness } from "./identity.js";
import { publishShell, resumed } from "./restored.js";

// When a launch began, by terminal. A pane that is closed meanwhile never gets to its end, so an entry
// only counts for a while.
const LAUNCH_MS = 30_000;
const launching = new Map();

function isLaunching(terminal) {
  return Date.now() - (launching.get(terminal) ?? 0) < LAUNCH_MS;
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

export function resumeTarget(pane, list) {
  if (!pane?.program?.shell || pane.status || pane.program.agent || pane.checkingResume) return null;
  const term = list.find((item) => item.address === pane.terminal);
  if (!term || term.status || term.program?.agent || term.state !== "live") return null;
  const match = /^(?:([\w][\w.-]*)\/)?(t[\da-z]+)$/u.exec(term.address);
  const cwd = term.cwd || pane.cwd;
  if (!match || typeof cwd !== "string" || !cwd.startsWith("/")) return null;
  const [, machine, parent] = match;
  const labels = term.labels || {};
  const session = labels["ork.session"];
  const args = resumeArgs(labels["ork.harness"], session);
  if (!args) return null;
  const name = String(labels["ork.name"] || "").split("-", 1)[0] || args[0];
  const prefix = machine ? machine + "/" : "";
  const existing = list.find(
    (other) =>
      other.address !== term.address &&
      other.state === "live" &&
      (prefix ? other.address.startsWith(prefix) : !other.address.includes("/")) &&
      other.labels?.["ork.session"] === session &&
      (other.parent === term.address || other.program?.agent || other.status),
  );
  return {
    pane: pane.pane,
    terminal: term.address,
    pid: term.foreground?.pid || term.pid,
    machine: machine || null,
    harness: args[0],
    session,
    name,
    cwd,
    task: labels["ork.focus"],
    existing: existing?.address,
    args: [
      "run", "--json", "--bg", "--rm", "--no-notify",
      ...(machine ? ["--on", machine] : []),
      "--parent", parent, "--cwd", cwd,
      "--label", "ork.session=" + session, "--", ...args,
    ],
  };
}

// A restored shell without job control can own the foreground group while it
// waits for Codex. Check the direct child on that machine. Return only a bit.
const PROBE = String.raw`
  children=$(pgrep -P "$1" -x codex) || { [ "$?" = 1 ] || exit 1; echo 0; exit; }
  table=$(ps -ww -p "$(echo "$children" | paste -sd, -)" -o ppid= -o comm= -o args=) || exit 1
  printf '%s\n' "$table" | awk -v parent="$1" -v id="$2" '
    $1 == parent && $2 ~ /(^|\/)codex$/ && $3 ~ /(^|\/)codex$/ {
      if (($4 == "resume" && $5 == id) || ($4 == "--no-daemon" && $5 == "resume" && $6 == id)) found=1
    }
    END { print found+0 }'
`;

function canProbe(target) {
  return Number.isSafeInteger(target?.pid) && target.pid > 0 && target.harness === "codex";
}

async function running(target) {
  const result = await exec("/bin/sh", ["-c", PROBE, "ork", String(target.pid), target.session],
    { on: target.machine, timeout: 2500 }).catch(() => null);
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
    if (!canProbe(target) || target.existing) continue;
    const live = await running(target);
    if (current(target)?.pid === target.pid) publishShell(target, live);
  }
}

export function checkShell(view, cx, pane, list) {
  const target = cx && !checking() && pane?.program?.shell && resumeTarget(pane, list);
  const key = canProbe(target) ? JSON.stringify([target.terminal, target.pid, target.session]) : null;
  if (view.shellCheck?.key !== key && view.shellCheck) stopShellCheck(view);
  if (!key) return pane;
  if (!view.shellCheck) {
    const check = { key, busy: false };
    const refresh = (ctx) => {
      if (check.busy || window()?.visible === false) return;
      check.busy = true;
      ctx.spawn(async (asyncCx) => {
        const live = await running(target);
        check.busy = false;
        if (view.shellCheck !== check) return;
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
  return resumed(pane);
}

function current(target) {
  const source = panes().find((pane) => pane.pane === target.pane);
  const focus = focused();
  if (focus?.pane === target.pane && focus.shown && focus.shown !== target.terminal) return null;
  const next = resumeTarget(source, terminals());
  return next?.terminal === target.terminal &&
    next.session === target.session &&
    next.cwd === target.cwd && next.harness === target.harness
    ? next
    : null;
}

export async function resumeInPane(target, cx) {
  if (isLaunching(target.terminal)) return;
  const next = current(target);
  if (!next) {
    notify({ title: "The terminal has changed", level: "warning" });
    return;
  }
  if (next.existing) {
    const visible = panes().find((pane) => pane.terminal === next.existing);
    if (visible) run("pane.focus", { pane: visible.pane });
    else run("terminal.show", { pane: next.pane, terminal: next.existing });
    return;
  }
  launching.set(next.terminal, Date.now());
  cx.notify();
  try {
    if (canProbe(next)) {
      const live = await running(next);
      const fresh = current(next);
      if (live !== false || !fresh || fresh.existing || fresh.pid !== next.pid) {
        notify({ title: live ? "Already running in this pane" : "Couldn’t verify the session. Try again.", level: "warning" });
        return;
      }
    }
    const result = await hc(next.args);
    if (result.code !== 0) throw new Error("Launch failed");
    const { address } = JSON.parse(result.stdout);
    if (!address || address === next.terminal) throw new Error("Missing child");
    for (let attempt = 0; attempt < 20; attempt++) {
      const child = terminals().find((item) => item.address === address);
      if (child?.state === "live" && child.labels?.["ork.session"] === next.session) break;
      if (attempt === 19 || child?.state === "finished") throw new Error("Session unavailable");
      await cx.sleep(100);
    }
    if (current(next)) run("terminal.show", { pane: next.pane, terminal: address });
    else {
      notify({
        title: "Session opened",
        action: { name: "agent.focus", args: { terminal: address } },
      });
    }
  } catch {
    notify({
      title: "Couldn’t resume " + next.name,
      body: "Check the connection, folder and agent installation.",
      level: "error",
    });
  } finally {
    launching.delete(next.terminal);
    cx.notify();
  }
}

export function resumeButton(target, t) {
  const isBusy = isLaunching(target.terminal);
  const label = isBusy ? "Resuming…" : (target.existing ? "Show " : "Resume ") + target.name;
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
