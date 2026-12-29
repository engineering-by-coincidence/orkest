// Machine-wide work that needs coordination. Both desk styles use the same status snapshot.
import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { agents } from "herdr";
import { parseJsonSafe } from "./controller.js";
import { cleanText, formatRelativeAge, isRemoteTerminal, mixColors, repoBasename } from "./identity.js";
import { attentionGlow } from "./attention.js";
import { attentionInbox, sharedCheckouts } from "./inbox.js";

export function coordinationBar(view, t, { iconButton, GUTTER, TYPE, renderQuietButton }) {
  const bar = h_flex().w_full().flex_none().items_center().px(GUTTER).py(6).gap(5).bg(t.chrome)
    .border_b_1().border_color(t.border);
  const action = (id, label, target, tip) => renderQuietButton(id, label, t, (_ev, cx) => {
    view.navigate(target);
    view.focusHandle.focus();
    cx.notify();
  }).accessibility_label(tip).tooltip(tip);
  if (view.coordination) {
    bar.child(div().min_w(0).flex_1().truncate().text_size(TYPE.body).font_semibold().child("Coordination"));
    if (!view.statusData?.gate?.quiet) {
      bar.child(action("coord-message", "Message", "peers", "Choose a recipient (1)"));
      bar.child(action("coord-new", "New", "new-agent", "Launch an agent (2)"));
    }
  } else {
    bar.child(action("desk-inbox", "‹ Coordination", "inbox", "Back to Coordination (5)"))
      .child(div().flex_1());
    if (view.inboxKey && !view.showMission) {
      bar.child(action("coord-recipient", "Change", "peers", "Choose another recipient"));
    }
  }
  return bar.child(iconButton("coord-refresh", "ork/refresh", "Refresh status (R)", t,
    (_ev, cx) => view.refreshSoon(cx), view.isRefreshing));
}

// A picker is transient. Only the chosen session gets a card, with its own actions and draft.
export function renderDeskAction(view, t, inbox, { GUTTER, TYPE, control, renderInput, renderInboxItem, renderNewAgentForm }) {
  const body = v_flex().flex_1().min_h(0).w_full().px(GUTTER).py(6).gap(5).overflow_y_scrollbar();
  if (view.showMission) return body.child(renderNewAgentForm(view, t));
  const selected = view.inboxSelection(inbox);
  if (selected) return body.child(renderInboxItem(view, t, selected, true));
  if (view.inboxKey) return body.child(div().text_color(t.muted).child("Session no longer available."));
  body.child(div().text_size(TYPE.body).font_semibold().child("Choose a recipient"))
    .child(h_flex().w_full().flex_none().child(renderInput(view, view.agentSearch, t).accessibility_label("Find a recipient")));
  const rows = inbox.rows.filter((row) => isRemoteTerminal(row)
    ? row.terminal && row.kind !== "run" : row.session || row.terminal || row.runId != null);
  if (!rows.length) body.child(div().text_color(t.muted).child("No matching sessions"));
  for (const row of rows) {
    const title = row.task || row.shortName || row.harness;
    const detail = [row.machine || row.space || repoBasename(row.cwd), row.harness, row.shortName]
      .filter((part) => part && part !== title).join(" · ");
    body.child(control("recipient-" + row.id, t).flex().flex_col().items_start().w_full().flex_none().gap(2).px(6).py(6).rounded(4)
      .hover((s) => s.bg(t.hover)).accessibility_label("Message " + title + " " + detail)
      .on_click((_ev, cx) => view.inspectAgent(row, cx, true))
      .child(div().w_full().truncate().text_size(TYPE.body).child(title))
      .child(div().w_full().truncate().text_color(t.muted).text_size(TYPE.meta).child(detail)));
  }
  return body;
}

function duration(ms) {
  if (!Number.isFinite(ms)) return "—";
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (ms > 0 && ms < 1000) return "<1s";
  if (seconds < 60) return seconds + "s";
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? minutes + "m " + seconds % 60 + "s" : Math.floor(minutes / 60) + "h " + minutes % 60 + "m";
}

function attentionCard(view, t, row, { control, GUTTER, TYPE }) {
  const title = row.attention || row.task || "Waiting for input";
  const about = [row.machine || row.space || repoBasename(row.cwd), row.harness, row.shortName];
  const detail = [...new Set(about.filter((label) => label && label !== title))].join(" · ");
  const ink = mixColors(t.foreground, t.blocked, 0.55);
  const card = control("inspect-request" + row.id, t).relative().w_full().flex_none().flex().items_center()
    .px(13).py(11).gap(10).rounded(10).bg(t.surface).border_1().border_color(mixColors(t.border, t.blocked, 0.62))
    .hover((s) => s.bg(t.hover).border_color(t.blocked)).accessibility_label("Inspect " + title + " " + detail)
    .tooltip(title).on_click((_ev, cx) => view.inspectAgent(row, cx))
    .child(attentionGlow(t.blocked, 9))
    .child(v_flex().min_w(0).flex_1().gap(4)
      .child(h_flex().items_center().gap(7).text_size(TYPE.meta).text_color(ink)
        .child(div().size(8).rounded_full().bg(t.blocked))
        .child(div().flex_1().font_semibold().truncate().child("Needs attention"))
        .child(formatRelativeAge(row.since)))
      .child(div().w_full().text_size(TYPE.title + 1).font_semibold().text_color(t.foreground).truncate().child(title))
      .child(div().w_full().text_size(TYPE.meta).text_color(t.muted).truncate().child(detail)))
    .child(div().text_size(22).text_color(ink).child("›"));
  return div().w_full().flex_none().px(GUTTER).pt(GUTTER).child(card);
}

export function renderCoordination(view, t, controls) {
  const { GUTTER, TYPE, renderQuietButton } = controls;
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
  const snapshot = view.statusData;
  if (view.statusFailed || !snapshot || !Array.isArray(snapshot.sessions)) {
    note(!view.statusFailed && !snapshot ? "Reading Orkest status…" : "Status unavailable. Refresh to retry.");
    return body;
  }
  const { rows } = view.directory(true);
  const snoozes = parseJsonSafe(localStorage.getItem("ork.snoozes")) || {};
  const { waiting } = attentionInbox(rows, agents(), snoozes);
  for (const row of waiting) body.child(attentionCard(view, t, row, controls));
  renderQuiet(view, t, entry, renderQuietButton);
  const stamp = snapshot.gate?.handoff_ms;
  if (stamp) {
    const open = view.handoffVisible();
    const label = view.readingHandoff ? "Reading…" : open ? "Hide" : "View";
    entry("Resume points", formatRelativeAge(stamp), renderQuietButton("gate-notes", label, t,
      (_ev, cx) => view.toggleHandoff(cx), { disabled: Boolean(view.readingHandoff) }));
    if (open) {
      const notes = view.handoff.sessions || [];
      if (!notes.length) note("No open sessions at pause.");
      for (const session of notes) {
        const title = session.focus || session.name;
        const where = [repoBasename(session.worktree), session.branch, session.harness, session.name].filter(Boolean).join(" · ");
        entry(title, session.next || (session.active ? "Checkpoint pending" : "Idle at pause"), null, where);
      }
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
      const title = row.task || row.harness;
      entry(title, [row.harness, row.modelShort].filter(Boolean).join(" · "),
        renderQuietButton("inspect-tree" + row.id, "Inspect", t, (_ev, cx) => view.inspectAgent(row, cx))
          .accessibility_label("Inspect " + title));
    }
  }
  return body;
}

function renderQuiet(view, t, entry, renderQuietButton) {
  const { gate, sessions, runs } = view.statusData;
  if (typeof gate?.is_taken !== "boolean") return;
  const paused = gate.quiet?.mode === "paused";
  const urgent = gate.quiet?.mode === "urgent";
  if (urgent) {
    entry("Urgent benchmark", "New work is deferred until this command exits");
    return;
  }
  const button = renderQuietButton("gate-quiet", view.gateChanging ? "Saving…" : paused ? "Resume" : "Pause for reboot",
    t, (_ev, cx) => view.changePause(!paused, cx), { disabled: Boolean(view.gateChanging || view.isRefreshing) });
  if (!paused) {
    entry("This machine", "Ask agents to save and stop", button);
    return;
  }
  const pending = gate.quiet.pending || [];
  const working = sessions.filter((s) => s.state === "working" || s.agents?.length).length;
  const activity = [pending.length && pending.length + " missing notes", working && working + " working",
    runs?.length && runs.length + " delegations", gate.is_taken && "gate occupied", gate.queue?.length && "queue draining"]
    .filter(Boolean).join(" · ");
  entry(activity ? "Paused · wrapping up" : "Paused · tracked work quiet",
    activity || "Resume points saved locally", button);
  for (const name of pending) {
    const session = sessions.find((s) => s.name === name);
    entry(session?.focus || name, "Waiting for " + [session?.harness, name].filter(Boolean).join(" · "));
  }
}

function renderGate(view, t, { body, band, text, entry, heading, renderQuietButton }) {
  const { gate, now } = view.statusData;
  if (typeof gate?.is_taken !== "boolean") {
    heading("Build & test gate", "Unavailable");
  } else {
    const queue = Array.isArray(gate.queue) ? gate.queue : [];
    const state = gate.sampling ? "Checking load" : "Running";
    const waitingLabel = queue.length ? queue.length + " waiting" : gate.is_taken ? state : "Free";
    heading("Build & test gate", gate.quiet && !gate.is_taken ? "Held" : waitingLabel, queue.length ? t.accent : t.muted);
    const job = (holder, detail, label, color) => {
      const title = cleanText(holder?.command) || "Command unavailable";
      const folder = repoBasename(holder?.directory);
      entry(detail && folder ? title + " · " + folder : title, detail || folder, text(label, color).flex_none(),
        [title, holder?.directory].filter(Boolean).join(" · "));
    };
    if (gate.is_taken) job(gate.holder, "", state, t.working);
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
