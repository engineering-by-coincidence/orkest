// Machine-wide work that needs coordination. Both desk styles use the same status snapshot.
import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { agents } from "herdr";
import { parseJsonSafe } from "./controller.js";
import { cleanText, formatRelativeAge, repoBasename } from "./identity.js";
import { attentionInbox, sharedCheckouts } from "./inbox.js";

export function deskTabs(view, t, { control, iconButton, GUTTER, TYPE }) {
  const bar = h_flex().w_full().flex_none().items_center().px(GUTTER).py(6).gap(4).bg(t.chrome)
    .border_b_1().border_color(t.border);
  for (const [target, label, key] of [["inbox", "Coordination", 5], ["agents", "Directory", 1]]) {
    const on = view.coordination === (target === "inbox");
    bar.child(control("desk-" + target, t).h(26).px(8).rounded(3).flex().items_center()
      .text_size(TYPE.meta).font_semibold().bg(on ? t.selected : t.chrome).text_color(on ? t.foreground : t.muted)
      .hover((s) => s.bg(t.hover).text_color(t.foreground))
      .accessibility_label(label + (on ? " selected" : "")).tooltip(label + " (" + key + ")")
      .on_click((_ev, cx) => {
        if (!on) view.navigate(target);
        view.focusHandle.focus();
        cx.notify();
      }).child(label));
  }
  if (view.coordination) {
    bar.child(div().flex_1()).child(iconButton("coord-refresh", "ork/refresh", "Refresh status (R)", t,
      (_ev, cx) => view.refreshSoon(cx), view.isRefreshing));
  }
  return bar;
}

function duration(ms) {
  if (!Number.isFinite(ms)) return "—";
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (ms > 0 && ms < 1000) return "<1s";
  if (seconds < 60) return seconds + "s";
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? minutes + "m " + seconds % 60 + "s" : Math.floor(minutes / 60) + "h " + minutes % 60 + "m";
}

export function renderCoordination(view, t, { GUTTER, TYPE, renderQuietButton }) {
  const body = v_flex().id("coordination").w_full().flex_1().min_h(0).overflow_y_scrollbar().pb(GUTTER);
  const text = (value, color = t.foreground, tip = value) =>
    div().min_w(0).truncate().text_size(TYPE.meta).text_color(color).tooltip(tip).child(value);
  const band = () => h_flex().w_full().flex_none().items_center().px(GUTTER).gap(6);
  function heading(title, detail, color = t.muted) {
    body.child(band().mt(GUTTER).py(6).bg(t.raised).border_b_1().border_color(t.border)
      .child(text(title).font_semibold().text_size(TYPE.body).flex_1()).child(text(detail, color).flex_none()));
  }
  function note(message) {
    body.child(band().py(5).child(text(message, t.muted)));
  }
  function entry(title, description, extra, tip) {
    const lines = v_flex().min_w(0).flex_1().gap(2).child(text(title, t.foreground, tip).font_medium());
    if (description) lines.child(text(description, t.muted));
    const line = band().py(7).border_b_1().border_color(t.border).child(lines);
    if (extra) line.child(extra);
    body.child(line);
  }
  function inspect(row, group, title, detail) {
    entry(title, detail, renderQuietButton("inspect-" + group + row.id, "Inspect", t,
      (_ev, cx) => view.inspectAgent(row, cx)).accessibility_label("Inspect " + title));
  }

  const snapshot = view.statusData;
  if (view.statusFailed || !snapshot || !Array.isArray(snapshot.sessions)) {
    note(!view.statusFailed && !snapshot ? "Reading Orkest status…" : "Status unavailable. Refresh to retry.");
    return body;
  }
  const { rows } = view.directory(true);
  const snoozes = parseJsonSafe(localStorage.getItem("ork.snoozes")) || {};
  const { waiting } = attentionInbox(rows, agents(), snoozes);
  if (waiting.length) {
    heading("Needs attention", String(waiting.length), t.blocked);
    for (const row of waiting) {
      const about = [row.machine || row.space || repoBasename(row.cwd), row.harness, formatRelativeAge(row.since)];
      inspect(row, "request", row.attention || row.task || "Waiting for input", about.filter(Boolean).join(" · "));
    }
  }

  renderGate(view, t, { body, band, text, entry, heading, renderQuietButton });
  const groups = sharedCheckouts(snapshot.sessions, rows);
  heading("Shared worktrees", String(groups.length));
  if (!groups.length) note("No worktree has two active sessions.");
  for (const group of groups) {
    const name = repoBasename(group.project || group.path);
    const branch = cleanText(group.branch) || repoBasename(group.path);
    const expanded = view.expandedCheckout === group.path;
    const label = expanded ? "Hide" : "Show";
    const button = renderQuietButton("worktree-" + group.path, label, t, (_ev, cx) => {
      view.expandedCheckout = expanded ? "" : group.path;
      cx.notify();
    }).accessibility_label(label + " sessions in " + name + " on " + branch);
    entry(name + " · " + branch, group.members.length + " active sessions", button, group.path);
    if (!expanded) continue;
    for (const row of group.members) {
      inspect(row, "tree", row.task || row.harness, [row.harness, row.modelShort].filter(Boolean).join(" · "));
    }
  }
  return body;
}

function renderGate(view, t, { body, band, text, entry, heading, renderQuietButton }) {
  const { gate, now } = view.statusData;
  if (typeof gate?.is_taken !== "boolean") {
    heading("Build & test gate", "Unavailable");
  } else {
    const queue = Array.isArray(gate.queue) ? gate.queue : [];
    const waitingLabel = queue.length ? queue.length + " waiting" : gate.is_taken ? "Running" : "Free";
    heading("Build & test gate", waitingLabel, queue.length ? t.accent : t.muted);
    const job = (holder, detail, label, color) => {
      const title = cleanText(holder?.command) || "Command unavailable";
      const folder = repoBasename(holder?.directory);
      entry(detail && folder ? title + " · " + folder : title, detail || folder, text(label, color).flex_none(),
        [title, holder?.directory].filter(Boolean).join(" · "));
    };
    if (gate.is_taken) job(gate.holder, "", "Running", t.working);
    if (gate.companion) job(gate.companion, "", "Alongside", t.working);
    for (const ticket of view.fullQueue ? queue : queue.slice(0, 3)) {
      const reason = cleanText(ticket?.reason);
      const detail = reason === "exclusive command" ? "Needs exclusive access" : reason || "Waiting";
      job(ticket?.holder, detail, duration((now - ticket?.since) * 1000), t.accent);
    }
    if (queue.length > 3) {
      body.child(band().py(5).child(renderQuietButton("gate-more",
        view.fullQueue ? "Show fewer" : "Show all " + queue.length + " commands", t,
        (_ev, cx) => { view.fullQueue = !view.fullQueue; cx.notify(); })));
    }
    const recent = gate.recent;
    if (recent?.runs && typeof recent.last?.success === "boolean") {
      const last = recent.last;
      const time = formatRelativeAge(last.finished * 1000, now * 1000);
      const result = last.success ? "passed" : "failed";
      entry("Last check " + result, "Wait " + duration(last.wait_ms) + " · Run " + duration(last.run_ms),
        text(time && time !== "now" ? time + " ago" : time, t.muted));
      heading("Gate history", recent.runs + (recent.runs === 1 ? " run" : " runs"));
      const wait = duration(recent.wait_ms / recent.runs);
      const run = duration(recent.run_ms / recent.runs);
      entry("Avg wait " + wait + " · Avg run " + run,
        recent.failures + " failed · " + recent.joined + " ran alongside");
    }
  }
}
