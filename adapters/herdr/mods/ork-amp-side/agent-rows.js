// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, image, svg } from "gpui-kit";
import { panes, run, settings, shared, spaces } from "herdr";

import {
  AMP_AGENTS_SORT_KEY,
  AMP_STREAMING_KEY,
  AMP_TOKENS,
  ampMonoFont,
  resolveAmpPalette,
} from "./shared/amp-palette.js";
import { ampChevron, ampLedPip, ampMiniStreamEq, ampStatusChip, applyListRow } from "./shared/amp-ui.js";

const rank = { blocked: 4, done: 3, working: 2, live: 1.5, idle: 1 };
export const urgency = (status) => rank[status] ?? 0;
export const sections = { blocked: "NEEDS YOU", done: "DONE", working: "WORKING", live: "LIVE", idle: "IDLE" };
export const groupedBySpace = () => shared(AMP_AGENTS_SORT_KEY) === "grouped";

// Keep the same title rules as the shipped Agents list.
const clean = (s) =>
  (s ?? "").replace(
      /^(?:\[ [!.] \] |[✋⏳]\uFE0F?(?=\s)|(?!(?:\p{Emoji}\uFE0F|[#*]\u20E3))[^\p{L}\p{N}\p{Ps}\p{Pi}\p{Emoji_Presentation}])+/u,
      "",
    ).trim();

export function labelsFor(list) {
  const leads = new Map();
  for (const pane of panes()) {
    if (!pane.terminal) continue;
    const lead = leads.get(pane.tab);
    if (!lead || (!lead.program?.agent && (pane.program?.agent || (!lead.focused && pane.focused)))) {
      leads.set(pane.tab, pane);
    }
  }
  const tabs = new Map(spaces().flatMap((s) => s.tabs).map((tab) => [tab.id, tab]));
  const counts = new Map();
  for (const a of list) counts.set(a.tab, (counts.get(a.tab) ?? 0) + 1);
  const labels = new Map();
  const seen = new Map();
  for (const a of list) {
    const tab = tabs.get(a.tab);
    const many = counts.get(a.tab) > 1;
    const lead = many ? a : leads.get(a.tab);
    const program = lead?.program?.name;
    const live = clean(lead?.title);
    const path = /^[~/]|^[A-Za-z]:\\/u.test((lead?.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, ""));
    const telling =
      live &&
      live !== (lead?.terminal ?? lead?.address) &&
      live !== program &&
      !path &&
      !live.includes("@") &&
      live.toLowerCase() !== lead?.program?.key;
    const label = tab
      ? (tab.name === program || !tab.named || many) && telling
        ? live
        : tab.name
      : a.title || a.program?.name || "";
    const detail = /^\d+$/u.test(label) ? null : label;
    const key = JSON.stringify([a.space_name, detail]);
    seen.set(key, (seen.get(key) ?? 0) + 1);
    labels.set(a.address, { label, detail, key });
  }
  for (const entry of labels.values()) {
    if (entry.detail === null && seen.get(entry.key) > 1) entry.detail = entry.label;
  }
  return labels;
}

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

export function mark(t, p, status, compact = false, streaming = false, id = "ag") {
  const mono = ampMonoFont(settings(), shared);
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

export function renderAgentRow(
  listView,
  t,
  a,
  { label, detail },
  members,
  now,
  byPriority,
  folded,
  forced,
  labels,
  onToggleHelpers,
) {
  const p = resolveAmpPalette(t, settings(), shared);
  const monoFont = ampMonoFont(settings(), shared);
  const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
  const streamingMap = shared(AMP_STREAMING_KEY) || {};
  const isStreaming = Boolean(a.pane && streamingMap[a.pane]);
  const duration = age(now - listView.changed[a.address].at).toUpperCase();
  const machine = a.address.includes("/") ? a.address.split("/")[0] : null;
  const pic = appIcon(a.program, 13.5, t);
  const full = byPriority || a.pinned;
  const title = full
    ? a.space_name || label
    : (detail ?? (/^\d+$/u.test(label) ? a.program?.name || label : label));
  const rawAgent = labels?.["ork.name"] || labels?.["ork.session"];
  const agent = a.pane_name || rawAgent?.split("-")[0];
  const primaryName = (agent || title || "").toUpperCase();
  const spaceTag = full && agent && title && agent !== title ? title : "";
  const task = labels?.["ork.focus"] || detail;
  const subtitle =
    task && task !== agent && task !== title
      ? task
      : !full && agent && title && agent !== title
        ? title
        : "";
  const helperStatus = members.reduce(
    (top, kid) => (urgency(kid.status) > urgency(top) ? kid.status : top),
    null,
  );

  return applyListRow(
    v_flex().id(`agent-${a.address}`).py(subtitle ? 6 : 7).gap(3),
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
      ].filter(Boolean).join(" · "),
    ).tooltip([a.space_name, rawAgent, task, machine].filter(Boolean).join(" · "))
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
              .child(pic)
              .when(members.length > 0 && !forced, (iconEl) => iconEl.on_click(onToggleHelpers)),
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
        ).when(members.length > 0, (el) =>
          el.child(
            h_flex().id(`helper-fold-${a.address}`).gap(2).flex_none().items_center()
              .text_size(AMP_TOKENS.agentRow.metaSize)
              .text_color(folded ? (t[helperStatus] ?? t.dim) : t.dim).when(!forced, (btn) =>
                btn.h(16).px(3).rounded(2).cursor_pointer()
                  .hover((s) => s.bg(t.hover).text_color(t.foreground))
                  .on_click(onToggleHelpers).tooltip(folded ? "Show helpers" : "Hide helpers"),
              ).child(
                ampChevron(
                  `helper-chevron-${a.address}`,
                  !folded,
                  folded ? (t[helperStatus] ?? t.dim) : t.dim,
                  10,
                  settings().reduce_motion === true,
                ),
              ).when(folded, (btn) => btn.child(String(members.length))),
          ),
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
        ).child(mark(t, p, a.status, byPriority && !a.pinned, isStreaming, `ag-${a.address}`)),
    ).when(Boolean(subtitle), (el) =>
      el.child(
        etched(
          div().w_full().pl(AMP_TOKENS.agentRow.contentInset)
            .text_size(AMP_TOKENS.agentRow.taskSize)
            .line_height(AMP_TOKENS.agentRow.taskLineHeight)
            .text_color(a.focused ? t.muted : t.dim).truncate().child(subtitle),
        ),
      ),
    );
}

export function renderAgentSubRow(t, parent, { terminal: k, status, lines }, shown, listed, byPriority) {
  const p = resolveAmpPalette(t, settings(), shared);
  const monoFont = ampMonoFont(settings(), shared);
  const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
  const pic = appIcon(k.program, 14, t);
  return applyListRow(
    h_flex().id(`helper-${parent}-${k.address}`).h(26).pl(28).pr(AMP_TOKENS.row.pxSide)
      .items_center(),
    p,
    {
      active: k.address === shown,
      hoverBg: t.hover,
      railColor: k.address === shown ? t.accent : null,
      divided: true,
    },
  ).cursor_pointer().on_click(() =>
      run(listed.has(k.address) ? "pane.focus" : "terminal.peek", { terminal: k.address }),
    ).children(
      lines.map((line) =>
        div().self_start().mt(-4).w(9).h(17).mr(4).flex_none()
          .when(Boolean(line), (el) => el.border_l(1.5).border_color(t.border))
          .when(line === "└" || line === "├", (el) => el.border_b(1.5).rounded_bl(6)),
      ),
    ).when(Boolean(pic), (el) => el.child(div().mr(8).child(pic))).child(
      etched(
        div().flex_1().min_w(0).truncate().text_size(10.5)
          .text_color(k.address === shown ? t.foreground : t.muted)
          .child(k.name || k.template || k.program?.name || k.address),
      ),
    ).child(mark(t, p, status, byPriority, false, `sub-${k.address}`));
}
