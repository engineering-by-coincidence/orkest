// Attention inbox model, filter controls, and section list for the `ork` panel mod.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { agents, focused, panes, run, spaces } from "herdr";

import { renderDeskAction } from "./shared/coordination.js";
import { renderInboxItem, SNOOZES_STORAGE_KEY } from "./inbox-card.js";
import { renderNewAgentForm } from "./inspector-view.js";
import { parseJsonSafe } from "./shared/controller.js";
import {
  activeTerminal,
  attentionInbox,
  groupInbox,
  monitorRows,
} from "./shared/model.js";
import {
  agentLabel,
  choice,
  control,
  CONTROL_HEIGHT,
  GUTTER,
  renderInput,
  renderQuietButton,
  TYPE,
} from "./ui.js";

export const GROUPS_STORAGE_KEY = "ork.groups";

export function toggleGroupForView(view, section, cx) {
  view.openGroups[section.id] = !section.open;
  if (section.open && section.items.some((item) => item.key === view.inboxKey)) {
    view.selectAgent(null);
  }
  localStorage.setItem(GROUPS_STORAGE_KEY, JSON.stringify(view.openGroups));
  cx.notify();
}

export function revealSelectionForView(view, inbox, key = view.inboxKey) {
  let index = 1;
  for (const section of inbox.sections) {
    index++;
    if (!section.open) continue;
    const offset = section.items.findIndex((item) => item.key === key);
    if (offset !== -1) {
      view.agentScroll.scroll_to_item(index + offset);
      return;
    }
    index += section.items.length;
  }
}

export function focusSessionForView(view, terminal) {
  if (!terminal) {
    view.setBanner("This agent has no linked Herdr terminal.");
    return;
  }
  view.bannerText = "";
  const matches = panes().filter((candidate) => candidate.terminal === terminal);
  const pane =
    matches.find((item) => item.focused) ||
    matches.find((item) => item.tab === focused()?.tab) ||
    matches[0];
  if (pane) run("pane.focus", { pane: pane.pane });
  else run("agent.focus", { terminal });
}

export function openPeekForView(view, row, cx) {
  if (!row?.terminal || view.peekTerminal) return;
  view.peekTerminal = row.terminal;
  cx.notify();
  const clear = (context) => {
    view.peekTerminal = "";
    if (!view.isDisposed) context.notify();
  };
  try {
    run("terminal.peek", { terminal: row.terminal });
    view.peekTimer = cx.timer.after(4000, clear);
  } catch {
    view.setBanner("Couldn’t open the terminal preview.", "blocked");
    clear(cx);
  }
}

export function followFocusForView(view, inbox) {
  const previous = view.lastTerminal;
  view.lastTerminal = inbox.current;
  if (
    !inbox.current ||
    previous === inbox.current ||
    view.composing ||
    view.showScreen ||
    view.moreActions ||
    view.inboxInput.value()
  ) {
    return;
  }
  const active = inbox.visible.find((row) => row.current);
  if (view.inboxKey && view.inboxKey !== active?.key) view.selectAgent(active);
  if (active && previous !== undefined) revealSelectionForView(view, inbox, active.key);
}

export function buildInboxModel(view) {
  const directory = view.directory();
  const query = view.agentSearch.value();
  const rows = monitorRows(directory.rows, view.statusFilter, query);
  const current = activeTerminal(focused());
  for (const row of rows) row.current = Boolean(current && current === row.terminal);
  const snoozes = parseJsonSafe(localStorage.getItem(SNOOZES_STORAGE_KEY)) || {};
  const grouped = groupInbox(
    rows,
    attentionInbox(rows, agents(), snoozes),
    view.openGroups.idle,
    view.inboxKey,
  );
  for (const item of [...grouped.waiting, ...grouped.recent, ...grouped.snoozed]) {
    item.eventKey = item.key;
    item.key = item.id;
  }
  const sections = [
    ["waiting", "Needs you", grouped.waiting, true],
    ["recent", "Recent completions", grouped.recent, true],
    ["working", "In progress", grouped.active.filter((row) => row.status === "working"), true],
    [
      "completed",
      "Earlier completions",
      grouped.active.filter((row) => row.status === "done"),
      true,
    ],
    ["idle", "Idle", grouped.idle, grouped.expanded],
    ["snoozed", "Snoozed", grouped.snoozed, false],
  ]
    .filter((section) => section[2].length > 0)
    .map(([id, title, items, initial]) => ({
      id,
      title,
      items,
      open: view.openGroups[id] ?? initial,
    }));
  const visible = sections
    .filter((section) => section.open && section.id !== "snoozed")
    .flatMap((section) => section.items);
  return { rows, sections, visible, current };
}

function sectionToggle(view, t, section) {
  const { id, title, items, open } = section;
  const label = (open ? "Collapse " : "Expand ") + title + " (" + items.length + ")";
  return control("group-" + id, t)
    .flex()
    .items_center()
    .w_full()
    .flex_none()
    .h(CONTROL_HEIGHT)
    .mt(3)
    .px(4)
    .gap(6)
    .rounded(6)
    .accessibility_label(label)
    .tooltip(label)
    .hover((style) => style.bg(t.hover))
    .on_click((_ev, cx) => view.toggleGroup(section, cx))
    .child(
      svg("mods/workspace-chrome/chevron-" + (open ? "down" : "right") + ".svg")
        .size(17)
        .text_color(t.foreground),
    )
    .child(
      div()
        .flex_1()
        .min_w(0)
        .truncate()
        .text_size(TYPE.title)
        .font_semibold()
        .text_color(id === "waiting" ? t.blocked : t.foreground)
        .child(title),
    )
    .when(!open && items.some((item) => item.current), (el) =>
      el.child(agentLabel("Current", t.accent)),
    )
    .child(div().text_size(TYPE.meta).text_color(t.muted).child(String(items.length)));
}

function renderMonitorControls(view, t) {
  if (view.showMission) {
    return renderNewAgentForm(view, t).pb(7).border_b_1().border_color(t.border);
  }
  const list = spaces();
  const scope = view.scopeId
    ? list.find((space) => space.id === view.scopeId)
    : view.activeSpace();
  const statuses = [
    ["", "All statuses"],
    ["blocked", "Needs you"],
    ["working", "Working"],
    ["done", "Done"],
    ["idle", "Idle"],
  ];
  const filter = (id, title) =>
    renderQuietButton(id, div().min_w(0).truncate().child(title + " ▾"), t, (_ev, cx) => {
      view.menu = view.menu === id ? "" : id;
      cx.notify();
    })
      .flex_1()
      .min_w(0)
      .accessibility_label("Filter by " + id + ": " + title);
  const name = view.allSpaces ? "All spaces" : scope?.name || "No space";
  return v_flex()
    .w_full()
    .flex_none()
    .gap(5)
    .pb(6)
    .border_b_1()
    .border_color(t.border)
    .child(
      h_flex()
        .items_center()
        .gap(5)
        .child(
          div()
            .flex_1()
            .min_w(0)
            .truncate()
            .text_size(TYPE.title)
            .font_semibold()
            .tooltip(name)
            .child(name),
        )
        .child(
          renderQuietButton("mission", "+ New agent", t, (_ev, cx) => {
            view.openNewAgentForm(scope);
            cx.notify();
          }),
        ),
    )
    .child(
      h_flex()
        .w_full()
        .gap(5)
        .child(filter("space", view.scopeId || view.allSpaces ? "Change space" : "This space"))
        .child(
          filter(
            "status",
            statuses.find(([id]) => id === view.statusFilter)?.[1] || "Unknown status",
          ),
        ),
    )
    .when(view.menu === "space", (el) =>
      el.children(
        [
          ["", "This space"],
          ["all", "All spaces"],
          ...list.map((space) => [space.id, space.name]),
        ].map(([id, title]) =>
          choice(
            t,
            "scope-" + (id || "current"),
            title,
            (cx) => view.chooseScope(id, cx),
            id === (view.allSpaces ? "all" : view.scopeId),
          ),
        ),
      ),
    )
    .when(view.menu === "status", (el) =>
      el.children(
        statuses.map(([id, title]) =>
          choice(
            t,
            "status-" + (id || "all"),
            title,
            (cx) => {
              view.statusFilter = id;
              view.menu = "";
              view.selectAgent(null);
              cx.notify();
            },
            view.statusFilter === id,
          ),
        ),
      ),
    )
    .child(
      h_flex()
        .w_full()
        .gap(4)
        .child(
          renderInput(view, view.agentSearch, t).accessibility_label("Search all agent statuses"),
        )
        .when(Boolean(view.agentSearch.value()), (el) =>
          el.child(
            renderQuietButton("clear-search", "Clear", t, (_ev, cx) => {
              view.agentSearch.set_value("");
              cx.notify();
            }),
          ),
        ),
    );
}

export function renderInbox(view, t, inbox) {
  if (view.deskAction) {
    return renderDeskAction(view, t, inbox, { GUTTER, TYPE, control, renderInput, renderInboxItem, renderNewAgentForm });
  }
  const selected = view.inboxSelection(inbox);
  return v_flex()
    .flex_1()
    .min_h(0)
    .w_full()
    .child(
      v_flex()
        .flex_1()
        .min_h(0)
        .overflow_y_scrollbar()
        .track_scroll(view.agentScroll)
        .px(GUTTER)
        .gap(5)
        .child(renderMonitorControls(view, t))
        .when(inbox.sections.length === 0, (el) =>
          el.child(
            div().py(14).text_size(TYPE.body).text_color(t.muted).child("No matching agents"),
          ),
        )
        .children(
          inbox.sections.flatMap((section) => {
            const header = sectionToggle(view, t, section);
            if (!section.open) return [header];
            return [
              header,
              ...section.items.map((item) =>
                renderInboxItem(view, t, item, selected?.key === item.key),
              ),
            ];
          }),
        ),
    );
}
