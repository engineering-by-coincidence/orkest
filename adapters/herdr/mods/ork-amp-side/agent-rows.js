// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, v_flex } from "gpui-base";
import { div, image, svg } from "gpui-kit";
import { run, shared } from "herdr";
import { contextLine, describeHelper } from "./shared/navigation.js";

import { AMP_AGENTS_SORT_KEY, AMP_TOKENS } from "./shared/amp-palette.js";
import { ampChevron, ampLedPip, ampMiniStreamEq, ampStatusChip, ampTreeLines, applyListRow } from "./shared/amp-ui.js";

const rank = { blocked: 4, done: 3, working: 2, live: 1.5, idle: 1 };
export const urgency = (status) => rank[status] ?? 0;
export const sections = { blocked: "NEEDS YOU", done: "DONE", working: "WORKING", live: "LIVE", idle: "IDLE", waiting: "WAITING" };
export const groupedBySpace = () => shared(AMP_AGENTS_SORT_KEY) === "grouped";

export function age(ms) {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return "<1m";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours}h` : `${Math.floor(hours / 24)}d`;
}

export function appIcon(program, size, t) {
  if (!program?.icon) return null;
  return program.tint
    ? svg(program.icon).size(size).flex_none().text_color(t.foreground)
    : image(program.icon).size(size).flex_none();
}

// `look` holds what `rows` read once: a read from Herdr per row adds up to hundreds in one render.
export function mark({ t, p, mono }, status, compact = false, streaming = false, id = "ag") {
  if (status === "blocked") {
    return ampStatusChip(p, mono, {
      label: compact ? "!" : "ATTN",
      color: t.blocked,
      bg: p.stateTintBg.blocked,
      borderColor: `${t.blocked}66`,
      tooltip: "Needs you",
    });
  }
  const slot = h_flex().w(14).flex_none().items_center().justify_center();
  if (status === "working") {
    const indicator = streaming
      ? ampMiniStreamEq(id, [t.working, p.isLight ? t.working : p.lcdPhosphor, t.accent])
      : ampLedPip(t.working, true, 5.5, 0.3);
    if (!compact) {
      return ampStatusChip(p, mono, {
        label: "WORK",
        color: t.working,
        bg: p.stateTintBg.working,
        borderColor: `${t.working}48`,
        indicator,
        tooltip: streaming ? "Working · streaming output" : "Working",
      });
    }
    return slot.tooltip(streaming ? "Working · streaming output" : "Working").child(indicator);
  }
  if (status === "waiting") {
    const indicator = svg("mods/workspace-chrome/clock.svg").size(10.5).flex_none().text_color(t.accent);
    const tooltip = "Waiting at the gate";
    if (compact) return slot.tooltip(tooltip).child(indicator);
    return ampStatusChip(p, mono, {
      label: "WAIT", color: t.accent, bg: p.stateTintBg.working, borderColor: `${t.accent}48`, indicator, tooltip,
    });
  }
  if (status === "done") {
    const indicator = svg("mods/workspace-chrome/check.svg").size(10.5).flex_none()
      .text_color(t.done);
    if (!compact) {
      return ampStatusChip(p, mono, {
        label: "DONE",
        color: t.done,
        bg: p.stateTintBg.done,
        borderColor: `${t.done}48`,
        indicator,
        tooltip: "Done",
      });
    }
    return slot.tooltip("Done").child(indicator);
  }
  if (status === "live") return slot.tooltip("Session running").child(ampLedPip(t.muted));
  if (status === "idle") {
    const indicator = ampLedPip(p.ledOff, false, 5.5, 0.3);
    if (!compact) {
      return ampStatusChip(p, mono, {
        label: "IDLE",
        color: t.dim,
        indicator,
        tooltip: "Idle",
      });
    }
    return slot.tooltip("Idle").child(indicator);
  }
  return slot;
}

export function renderAgentRow(listView, look, a, now, byPriority, labels) {
  const { t, p, mono } = look;
  const etched = (el) => (mono ? el.font_family(mono) : el);
  const isStreaming = Boolean(a.pane && look.streaming[a.pane]);
  const duration = age(now - listView.changed[a.address].at).toUpperCase();
  const machine = a.address.includes("/") ? a.address.split("/")[0] : null;
  const pic = appIcon(a.program, 13.5, t);
  const full = byPriority || a.pinned;
  const namedTab = /^\d+$/u.test(a.tab_name) ? "" : a.tab_name;
  const detail = namedTab || a.agent?.live || a.program?.name || "";
  const title = full ? a.space_name || detail : detail;
  const rawAgent = a.agent?.full || labels?.["ork.name"];
  const agent = a.pane_name || a.agent?.alias || rawAgent?.split("-")[0];
  const primaryName = (agent || title || "").toUpperCase();
  const spaceTag = full && agent && title && agent !== title ? title : "";
  const task = (a.agent ? a.agent.task : labels?.["ork.focus"]) || detail;
  const subtitle =
    task && task !== agent && task !== title
      ? task
      : !full && agent && title && agent !== title
        ? title
        : "";
  const update = a.agent?.update;
  if (a.agent?.waits) a = { ...a, status: "waiting" };
  return applyListRow(
    v_flex().id(`agent-${a.address}`).py(subtitle || update ? 6 : 7).gap(3),
    p,
    {
      active: a.focused,
      hoverBg: t.hover,
      railColor: a.focused ? t.accent : null,
      px: AMP_TOKENS.row.pxSide,
      divided: true,
    },
  ).cursor_pointer().accessibility_label(
      [
        primaryName,
        a.space_name,
        a.focused && "Current",
        a.status === "blocked" ? "Needs you" : a.status,
        task,
        update,
      ].filter(Boolean).join(" · "),
    ).tooltip([a.space_name, rawAgent, task, update, machine].filter(Boolean).join(" · "))
    .on_hover((over, cx) => {
      if (over) listView.hovered = a.address;
      else if (listView.hovered === a.address) listView.hovered = null;
      cx.notify();
    }).on_click(() => run("pane.focus", { pane: a.pane })).child(
      h_flex().w_full().items_center().gap(AMP_TOKENS.agentRow.iconGap)
        .when(Boolean(pic), (el) =>
          el.child(
            h_flex().id(`agent-icon-${a.address}`).w(AMP_TOKENS.agentRow.iconSlot)
              .h(AMP_TOKENS.agentRow.iconSlot).flex_none().items_center().justify_center()
              .child(pic),
          ),
        ).child(
          etched(
            div().flex_initial().min_w(0).truncate().text_size(AMP_TOKENS.agentRow.nameSize)
              .font_bold().text_color(a.focused ? t.foreground : t.muted).child(primaryName),
          ),
        ).when(Boolean(spaceTag), (el) =>
          el.child(
            etched(
              div().flex_initial().min_w(0).truncate().text_size(AMP_TOKENS.agentRow.metaSize)
                .text_color(a.focused ? t.accent : t.dim)
                .child(`// ${spaceTag}`),
            ),
          ),
        ).child(div().flex_1()).when(Boolean(machine), (el) =>
          el.child(svg("mods/workspace-chrome/server.svg").size(12).flex_none().text_color(t.dim)),
        ).when(listView.hovered === a.address, (el) =>
          el.child(
            div().id(`pin-${a.address}`).p(2).rounded(2).flex_none().text_color(t.dim)
              .cursor_pointer().hover((s) => s.bg(t.hover).text_color(t.foreground))
              .tooltip(a.pinned ? "Unpin" : "Pin to the top").on_click((_e, cx) => {
                cx.stop_propagation();
                listView.togglePin(a, cx);
              })
              .child(svg(`mods/workspace-chrome/${a.pinned ? "pin-off" : "pin"}.svg`).size(12)),
          ),
        ).when(listView.hovered !== a.address, (el) =>
          el.child(
            etched(
              div().flex_none().text_size(AMP_TOKENS.agentRow.badgeSize).font_medium()
                .text_color(t.dim).child(duration),
            ),
          ),
        ).child(mark(look, a.status, byPriority && !a.pinned, isStreaming, `ag-${a.address}`)),
    ).children([subtitle, update].filter(Boolean).map((line) =>
      etched(below(line, line === update && a.status === "blocked" ? t.blocked : a.focused ? t.muted : t.dim)
        .pl(AMP_TOKENS.agentRow.contentInset))));
}

const below = (line, color) => div().w_full().text_size(AMP_TOKENS.agentRow.taskSize)
  .line_height(AMP_TOKENS.agentRow.taskLineHeight).text_color(color).truncate().child(line);

export function taskDisclosure({ t, mono, still }, parent, kids, folded, forced, toggle) {
  const label = kids.every(({ terminal }) => terminal.program?.agent) ? "Helpers" : "Background tasks";
  const id = `helper-fold-${parent}`;
  const action = (folded ? "Show " : "Hide ") + label.toLowerCase();
  const row = forced ? h_flex().id(id) : Button.new(id).tab_stop(true).flex().cursor_pointer()
    .on_click(toggle).hover((s) => s.bg(t.hover)).focus((s) => s.bg(t.selected)).tooltip(action);
  return row.flex_none().w_full().h(AMP_TOKENS.header.groupHeight).pl(AMP_TOKENS.agentRow.contentInset)
    .pr(AMP_TOKENS.row.pxSide).items_center().gap(AMP_TOKENS.agentRow.iconGap)
    .accessibility_label(contextLine(forced ? label : action, String(kids.length)))
    .when(Boolean(mono), (el) => el.font_family(mono)).text_size(AMP_TOKENS.type.section).text_color(t.muted)
    .child(forced ? div().w(10) : ampChevron(id + "-arrow", !folded, t.muted, 10, still))
    .child(div().flex_1().min_w(0).truncate().child(label.toUpperCase()))
    .child(div().flex_none().text_color(t.accent).child(String(kids.length)));
}

export function renderAgentSubRow(look, parent, { terminal: k, status, lines }, shown, listed, byPriority, now) {
  const { t, p, mono } = look;
  const etched = (el) => (mono ? el.font_family(mono) : el);
  const pic = appIcon(k.program, AMP_TOKENS.agentRow.iconSize, t);
  const { agent } = describeHelper(k);
  if (agent.waits) status = "waiting";
  const title = agent.task || agent.alias || k.program?.name || "Agent";
  const update = agent.update === title ? "" : agent.update;
  const elapsed = k.created_ms > 0 && k.created_ms <= now ? age(now - k.created_ms) : "";
  const state = k.status === "error" ? "Error" : sections[status] || "Live";
  const hint = contextLine(title, update, k.name, k.program?.name, state, elapsed);
  return applyListRow(
    Button.new(`helper-${parent}-${k.address}`).tab_stop(true).flex().focus((s) => s.bg(t.selected))
      .h(update ? 40 : 26).pl(28 + lines.length * 13).pr(AMP_TOKENS.row.pxSide).items_center(),
    p,
    {
      active: k.address === shown,
      hoverBg: t.hover,
      railColor: k.address === shown ? t.accent : null,
      divided: true,
    },
  ).cursor_pointer().tooltip(hint).accessibility_label(hint).on_click(() =>
      run(listed.has(k.address) ? "pane.focus" : "terminal.peek", { terminal: k.address }),
    ).child(ampTreeLines(lines, 28, t.border, 13)).child(
      v_flex().flex_1().min_w(0).child(
        h_flex().w_full().h(17).gap(AMP_TOKENS.agentRow.iconGap).items_center()
          .when(Boolean(pic), (el) => el.child(pic)).child(
            etched(
              div().flex_1().min_w(0).truncate().text_size(AMP_TOKENS.agentRow.taskSize)
                .text_color(k.address === shown ? t.foreground : t.muted).child(title),
            ),
          ).when(Boolean(elapsed), (el) =>
            el.child(
              etched(
                div().flex_none().text_size(AMP_TOKENS.agentRow.badgeSize).text_color(t.dim)
                  .child(elapsed.toUpperCase()),
              ),
            ),
          ).when(Boolean(status), (el) => el.child(mark(look, status, byPriority, false, `sub-${k.address}`))),
      ).when(Boolean(update), (el) =>
        el.child(etched(below(update, status === "blocked" ? t.blocked : t.dim).pl(pic ? 21 : 0))),
      ),
    );
}
