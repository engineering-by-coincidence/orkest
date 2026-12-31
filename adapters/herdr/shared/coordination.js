// Machine-wide work that needs coordination. Both desk styles use the same status snapshot.
import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { agents } from "herdr";
import { ampBrushedBg, ampChevron, ampCountBadge, ampGrooves, ampLedPip, ampVfdGlassBg, applySectionBand } from "./amp-ui.js";
import { parseJsonSafe } from "./controller.js";
import { cleanText, formatRelativeAge, isRemoteTerminal, mixColors, repoBasename } from "./identity.js";
import { attentionGlow } from "./attention.js";
import { attentionInbox, sharedCheckouts } from "./inbox.js";

export function coordinationBar(view, t, { iconButton, GUTTER, TYPE, renderQuietButton, p, tk }) {
  const bar = h_flex().relative().w_full().flex_none().items_center().px(GUTTER).gap(5).bg(t.chrome)
    .border_b_1().border_color(t.border);
  if (p) bar.h(tk.header.panelBarHeight).child(ampBrushedBg(p.barTop, p.barBot));
  else bar.py(6);
  const action = (id, label, target, tip) => renderQuietButton(id, label, t, (_ev, cx) => {
    view.navigate(target);
    view.focusHandle.focus();
    cx.notify();
  }).accessibility_label(tip).tooltip(tip);
  if (view.coordination) {
    bar.child(v_flex().min_w(0).flex_1()
      .child(div().truncate().text_size(tk?.type.label || TYPE.body).text_color(p?.sectionLabel || t.foreground)
        .font_semibold().child(p ? "COORDINATION" : "Coordination"))
      .child(div().truncate().text_size(tk?.type.badge || TYPE.meta).text_color(t.muted).child("All spaces")));
    if (!view.statusData?.gate?.quiet) {
      bar.child(iconButton("machine-options", "workspace-chrome/monitor", "This machine · Pause for reboot and resume points", t,
        (_ev, cx) => { view.machineOpen = !view.machineOpen; cx.notify(); }).when(Boolean(view.machineOpen),
        (el) => el.bg(t.selected).text_color(t.foreground)));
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

function attentionCard(view, t, row, { control, GUTTER, TYPE, p, tk }) {
  const title = row.attention || row.task || "Waiting for input";
  const reason = row.update === title ? "" : row.update;
  const about = [row.machine || row.space || repoBasename(row.cwd), row.harness, row.shortName];
  const detail = [...new Set(about.filter((label) => label && label !== title))].join(" · ");
  const ink = mixColors(p?.lcdInkFocus || t.foreground, t.blocked, 0.55);
  const radius = tk?.radius.md ?? 8;
  const card = control("inspect-request" + row.id, t).relative().w_full().flex_none().flex().items_center()
    .px(GUTTER).py(10).gap(8).rounded(radius).bg(p?.lcdBg || t.surface).border_1().border_color(mixColors(t.border, t.blocked, 0.62))
    .hover((s) => s.bg(p?.lcdSlotHover || t.hover).border_color(t.blocked))
    .accessibility_label(["Inspect", title, reason, detail].filter(Boolean).join(" "))
    .tooltip([title, reason].filter(Boolean).join("\n")).on_click((_ev, cx) => view.inspectAgent(row, cx))
    .when(Boolean(p), (el) => el.child(ampVfdGlassBg(p)).child(div().absolute().left(0).top(0).bottom(0).w(tk.row.railWidth).bg(t.blocked)))
    .child(attentionGlow(t.blocked, radius))
    .child(v_flex().min_w(0).flex_1().gap(4)
      .child(h_flex().items_center().gap(7).text_size(TYPE.meta).text_color(ink)
        .child(ampLedPip(t.blocked, false, 7))
        .child(div().flex_1().font_semibold().truncate().child(p ? "NEEDS ATTENTION" : "Needs attention"))
        .child(formatRelativeAge(row.since)))
      .child(div().w_full().text_size(TYPE.title).font_semibold().text_color(p?.lcdInkFocus || t.foreground)
        .whitespace_normal().line_height("18px").max_h(54).overflow_hidden().child(title))
      .when(Boolean(reason), (el) => el.child(div().w_full().text_size(TYPE.body).text_color(ink)
        .whitespace_normal().line_height("16px").max_h(32).overflow_hidden().child(reason)))
      .child(div().w_full().text_size(TYPE.meta).text_color(p?.lcdQuotaOkText || t.muted).truncate().child(detail)))
    .child(div().text_size(22).text_color(ink).child("›"));
  return div().w_full().flex_none().px(GUTTER).pt(GUTTER).child(card);
}

export function renderCoordination(view, t, controls) {
  const { GUTTER, TYPE, renderQuietButton, control, p, tk } = controls;
  const body = v_flex().id("coordination").w_full().flex_1().min_h(0).overflow_y_scrollbar().pb(GUTTER);
  const text = (value, color = t.foreground, tip = value) =>
    div().min_w(0).truncate().text_size(TYPE.meta).text_color(color).tooltip(tip).child(value);
  const band = () => h_flex().w_full().flex_none().items_center().px(GUTTER).gap(6);
  function heading(title, detail, accent = false) {
    if (p) {
      body.child(applySectionBand(h_flex().mt(tk.gap.section), p, { px: GUTTER, interactive: false })
        .child(text(title.toUpperCase(), p.sectionLabel).font_semibold().text_size(tk.type.section))
        .child(ampGrooves(p, 1, 0))
        .child(ampCountBadge(detail.toUpperCase(), accent ? p.lcdPeak : p.lcdInkFocus, p)));
    } else {
      body.child(band().mt(GUTTER).py(6).bg(t.raised).border_b_1().border_color(t.border)
        .child(text(title).font_semibold().text_size(TYPE.body).flex_1()).child(text(detail, accent ? t.accent : t.muted).flex_none()));
    }
  }
  function note(message) {
    body.child(band().py(5).child(text(message, t.muted)));
  }
  function entry(title, description, extra, tip, action) {
    const line = action ? control(action.id, t).flex().items_center().w_full().flex_none().px(GUTTER).gap(6)
      .hover((s) => s.bg(t.hover)).accessibility_label(action.label || title).on_click((_ev, cx) => action.click(cx)) : band();
    const lines = v_flex().min_w(0).flex_1().gap(2)
      .child(text(title, t.foreground, tip || title).text_size(TYPE.body).font_medium());
    if (description) lines.child(text(description, t.muted));
    line.py(7).border_b_1().border_color(p?.rowSubtleBorder || t.border).child(lines);
    if (extra) line.child(extra);
    if (action) line.child(ampChevron(action.id, action.open, t.muted, 12, view.reduceMotion));
    body.child(line);
  }
  const snapshot = view.statusData;
  if (view.statusFailed || !snapshot || !Array.isArray(snapshot.sessions)) {
    note(!view.statusFailed && !snapshot ? "Reading Orkest status…" : "Status unavailable. Refresh to retry.");
    return body;
  }
  const { rows } = view.directory(true);
  const snoozes = parseJsonSafe(localStorage.getItem("ork.snoozes")) || {};
  const { waiting, snoozed } = attentionInbox(rows, agents(), snoozes);
  const groups = sharedCheckouts(snapshot.sessions, rows);
  if (snapshot.gate?.quiet || view.machineOpen) renderMachine(view, t, { entry, note, renderQuietButton });
  for (const row of waiting) body.child(attentionCard(view, t, row, controls));
  if (!waiting.length && !groups.length && !snapshot.gate?.quiet) {
    const line = band().relative().py(9).rounded(tk?.radius.md || 4).bg(p?.lcdBg || t.raised);
    if (p) line.child(ampVfdGlassBg(p)).border_1().border_color(p.lcdInsetDark);
    const count = snoozed.filter((item) => item.status === "blocked").length;
    const message = count ? count + " snoozed" : "No pending requests";
    line.child(ampLedPip(p?.lcdPhosphor || t.working, false, 6))
      .child(text(p ? message.toUpperCase() : message, p?.lcdPhosphor || t.foreground).font_semibold());
    body.child(div().px(GUTTER).pt(GUTTER).flex_none().child(line));
  }
  body.child(band().pt(GUTTER).child(text("This computer", t.muted).font_semibold()));
  if (groups.length) heading("Shared worktrees", String(groups.length), true);
  for (const group of groups) {
    const name = repoBasename(group.project || group.path);
    const branch = cleanText(group.branch) || repoBasename(group.path);
    const expanded = view.expandedCheckout === group.path;
    entry(name + " · " + branch, group.members.length + " active sessions", null, group.path, {
      id: "worktree-" + group.path, open: expanded, label: (expanded ? "Hide" : "Show") + " sessions in " + name + " on " + branch,
      click(cx) { view.expandedCheckout = expanded ? "" : group.path; cx.notify(); },
    });
    if (!expanded) continue;
    for (const row of group.members) {
      const title = row.task || row.harness;
      entry(title, [row.shortName, row.harness, row.modelShort].filter(Boolean).join(" · "), null, null, {
        id: "inspect-tree" + row.id, label: "Inspect " + title, click: (cx) => view.inspectAgent(row, cx),
      });
    }
  }
  renderGate(view, t, { body, band, text, entry, heading, renderQuietButton });
  return body;
}

function renderMachine(view, t, { entry, note, renderQuietButton }) {
  const snapshot = view.statusData;
  if (typeof snapshot.gate?.is_taken !== "boolean") return note("Machine controls unavailable.");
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
    entry("This machine", "Save and stop agents", button);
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
    heading("Build & test gate", gate.quiet && !gate.is_taken ? "Held" : waitingLabel, queue.length > 0);
    const job = (holder, detail, label, color) => {
      const title = cleanText(holder?.command) || "Command unavailable";
      const folder = repoBasename(holder?.directory);
      entry(detail && folder ? title + " · " + folder : title, detail || folder, text(label, color).flex_none(),
        [title, holder?.directory].filter(Boolean).join(" · "));
    };
    if (gate.is_taken) job(gate.holder, "", state, t.working);
    if (gate.companion) job(gate.companion, "", "Alongside", t.working);
    for (const peer of gate.peers || []) job(peer, "", peer.harness || "Alongside", t.working);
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
      entry("Last check " + result, view.historyOpen ? "Wait " + duration(last.wait_ms) + " · Run " + duration(last.run_ms) : "",
        text(time && time !== "now" ? time + " ago" : time, last.success ? t.muted : t.blocked), "Gate history", {
          id: "gate-history", open: view.historyOpen, label: "Gate history, last check " + result,
          click(cx) { view.historyOpen = !view.historyOpen; cx.notify(); },
        });
      if (!view.historyOpen) return;
      heading("Gate history", recent.runs + (recent.runs === 1 ? " run" : " runs"));
      const wait = duration(recent.wait_ms / recent.runs);
      const run = duration(recent.run_ms / recent.runs);
      entry("Avg wait " + wait + " · Avg run " + run,
        recent.failures + " failed · " + recent.joined + " ran alongside");
    }
  }
}
