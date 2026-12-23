// Individual inbox agent card rendering (metadata, sub-agent rows, snooze, and inspector drawer).
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { settings } from "herdr";

import { renderAgentInspector } from "./inspector-view.js";
import { parseJsonSafe } from "./shared/controller.js";
import {
  agentAge,
  formatResetCountdown,
  repoBasename,
  statusLabel,
} from "./shared/identity.js";
import { agentDetails } from "./shared/model.js";
import {
  agentLabel,
  control,
  CONTROL_HEIGHT,
  drawer,
  iconButton,
  renderHarnessIcon,
  renderQuietButton,
  TYPE,
} from "./ui.js";

export const SNOOZES_STORAGE_KEY = "ork.snoozes";

function renderMetadata(t, location, model, context, tight) {
  return v_flex()
    .flex_1()
    .min_w(0)
    .gap(2)
    .tooltip(context)
    .text_size(TYPE.meta)
    .text_color(t.muted)
    .child(
      h_flex()
        .w_full()
        .items_center()
        .gap(tight ? 3 : 6)
        .when(location.length > 0, (line) =>
          line.children([
            svg("mods/workspace-chrome/folder.svg").size(13).flex_none(),
            div().min_w(0).truncate().font_medium().child(location.join(" / ")),
          ]),
        )
        .when(Boolean(model), (line) =>
          line.children([
            tight && location.length > 0
              ? div().flex_none().child("·")
              : svg("mods/workspace-chrome/layers.svg").size(13).flex_none(),
            div().min_w(38).truncate().child(model),
          ]),
        ),
    );
}

function snoozeButton(view, item, restore, t) {
  const act = (_event, cx) => {
    const snoozes = parseJsonSafe(localStorage.getItem(SNOOZES_STORAGE_KEY)) || {};
    const now = Date.now();
    for (const key of Object.keys(snoozes)) if (snoozes[key] <= now) delete snoozes[key];
    if (restore) delete snoozes[item.eventKey];
    else snoozes[item.eventKey] = now + 15 * 60_000;
    localStorage.setItem(SNOOZES_STORAGE_KEY, JSON.stringify(snoozes));
    if (item.key === view.inboxKey) view.selectAgent(null);
    cx.notify();
  };
  return restore
    ? renderQuietButton("restore-" + item.id, "Restore", t, act).tooltip("Show this event again")
    : iconButton(
        "snooze-" + item.id,
        "workspace-chrome/clock",
        "Snooze for 15 minutes · hides this event only",
        t,
        act,
      );
}

function renderSubAgentLines(item, t) {
  const subs = Array.isArray(item.subAgents) ? item.subAgents : [];
  return subs.map((sub) => {
    const head = sub.kind || sub.name || sub.id || "sub-agent";
    const desc = sub.task || (sub.kind && sub.name ? sub.name : "");
    const color = sub.status === "blocked" ? t.blocked : t.muted;
    return h_flex()
      .w_full()
      .items_center()
      .gap(5)
      .text_size(TYPE.meta)
      .text_color(color)
      .child(div().size(5).rounded_full().flex_none().bg(color))
      .child(
        div()
          .flex_1()
          .min_w(0)
          .truncate()
          .child([head, desc].filter(Boolean).join(" · ")),
      );
  });
}

export function renderInboxItem(view, t, item, isSelected) {
  const isSnoozed = item.until > Date.now();
  const isEvent = Boolean(item.eventKey);
  const repo = repoBasename(item.cwd);
  let report = item.activity;
  if (item.status === "blocked") {
    let next = "Review session";
    if (item.attention?.startsWith("Permission needed")) next = "Review request";
    if (item.attention?.startsWith("Question")) next = "Reply in session";
    if (item.attention?.startsWith("Sign-in required")) next = "Sign in";
    report = [item.attention || "Reason unavailable", item.terminal && next]
      .filter(Boolean)
      .join(" · ");
  }
  const location = [...new Set([view.allSpaces && item.space, repo].filter(Boolean))];
  const model = item.modelShort || item.model || item.harness;
  const details = isSelected ? agentDetails(item) : [];
  const branch = isSelected && item.branch;
  const context = [...new Set([...location, model, ...details, branch].filter(Boolean))].join(" · ");
  const timing = isSnoozed ? null : agentAge(item);
  const age = isSnoozed ? formatResetCountdown(item.until) : timing.statusAge;
  const ageTooltip = isSnoozed ? "Time until restored" : timing.detail || "Status duration";
  const compactAge = isSnoozed ? age : timing.compactIdle || timing.statusAge;
  const footerAge = isSnoozed ? age : timing.statusAge ? `for ${timing.statusAge}` : "";
  const isTight = isEvent && view.deckWidth < 330;
  const isCompact = item.status === "idle" && !isSelected && !item.current;
  const isShowFooter = Boolean(context || (!isCompact && (age || isEvent)));
  const surface = isEvent ? t.surface : t.canvas;
  const isNeedsYou = item.status === "blocked";
  const status = isNeedsYou ? "Needs you" : statusLabel(item.status);
  const edge = item.current ? t.accent : t.muted;

  const row = v_flex()
    .w_full()
    .flex_none()
    .rounded(6)
    .bg(isSelected ? t.selected : surface)
    .when(isNeedsYou || item.current || isSelected, (el) =>
      el.border_l(3).border_color(isNeedsYou ? t.blocked : edge),
    );

  const card = v_flex()
    .w_full()
    .pl(isSelected || isNeedsYou || item.current ? 5 : 8)
    .pr(8)
    .py(isCompact ? 4 : 6)
    .gap(2)
    .rounded(6)
    .id(`inbox-${item.id}`)
    .when(!isSnoozed, (c) =>
      c
        .tooltip(isSelected ? "Hide actions" : "Show actions and details")
        .cursor_pointer()
        .hover((el) => el.bg(t.hover))
        .on_click((_ev, cx) => {
          view.selectAgent(isSelected ? null : item);
          cx.notify();
        }),
    )
    .child(
      h_flex()
        .items_center()
        .gap(6)
        .child(renderHarnessIcon(item.icon, item.iconTint, 16, t.muted))
        .child(
          control("session-" + item.id, t)
            .min_w(0)
            .rounded(4)
            .flex()
            .items_center()
            .gap(3)
            .accessibility_label(
              (item.terminal ? "Open session for " : "Details for ") +
                item.shortName +
                (item.current ? " · Current" : "") +
                " · " +
                status,
            )
            .tooltip(item.fullName + (item.terminal ? " · Open session" : ""))
            .hover((el) => el.bg(t.hover))
            .on_click((_ev, cx) => {
              cx.stop_propagation();
              if (item.terminal) view.focusSession(item.terminal);
              else {
                view.selectAgent(item);
                cx.notify();
              }
            })
            .child(
              div()
                .min_w(0)
                .truncate()
                .text_size(TYPE.title)
                .font_bold()
                .text_color(t.foreground)
                .child(item.shortName),
            )
            .when(Boolean(item.terminal), (el) =>
              el.child(div().text_size(TYPE.body).text_color(t.muted).child("↗")),
            ),
        )
        .child(div().flex_1())
        .when(item.current, (el) =>
          el.child(
            div()
              .flex_none()
              .text_size(TYPE.meta)
              .font_semibold()
              .text_color(t.accent)
              .tooltip("Current session")
              .child(view.deckWidth >= 330 ? "Current" : "◆"),
          ),
        )
        .child(
          isCompact
            ? agentLabel(compactAge, t.muted, true).when(Boolean(compactAge), (el) =>
                el.tooltip(ageTooltip),
              )
            : div()
                .flex_none()
                .text_size(TYPE.meta)
                .text_color(isNeedsYou ? t.blocked : t.muted)
                .when(isNeedsYou, (el) => el.font_semibold())
                .child(status),
        )
        .when(!isSnoozed, (el) =>
          el.child(
            control(`details-${item.id}`, t)
              .size(CONTROL_HEIGHT)
              .flex_none()
              .flex()
              .items_center()
              .justify_center()
              .rounded(6)
              .accessibility_label(`${isSelected ? "Hide" : "Show"} details for ${item.shortName}`)
              .tooltip(isSelected ? "Hide actions" : "Show actions and details")
              .bg(isSelected ? t.chrome : surface)
              .hover((style) => style.bg(t.selected))
              .on_mouse_down("left", (_ev, cx) => cx.stop_propagation())
              .on_click((_ev, cx) => {
                cx.stop_propagation();
                view.selectAgent(isSelected ? null : item);
                cx.notify();
              })
              .child(
                svg(
                  isSelected
                    ? "mods/workspace-chrome/chevron-down.svg"
                    : "mods/workspace-chrome/chevron-right.svg",
                )
                  .size(14)
                  .text_color(t.foreground),
              ),
          ),
        ),
    )
    .when(Boolean(report), (el) =>
      el.child(
        div()
          .w_full()
          .whitespace_normal()
          .line_height("18px")
          .text_size(TYPE.body)
          .font_medium()
          .text_color(t.foreground)
          .child(report),
      ),
    )
    .when(Boolean(item.task && item.task !== report && item.task !== context), (el) =>
      el.child(
        div()
          .w_full()
          .text_size(TYPE.body)
          .line_height("18px")
          .text_color(report ? t.muted : t.foreground)
          .tooltip(item.task)
          .when(isCompact, (text) => text.truncate())
          .when(!isCompact, (text) => text.whitespace_normal())
          .child(item.task),
      ),
    )
    .when(isShowFooter, (el) =>
      el.child(
        h_flex()
          .w_full()
          .items_center()
          .gap(isTight ? 3 : 5)
          .mt(2)
          .child(renderMetadata(t, location, model, context, isTight))
          .when(!isCompact && Boolean(footerAge), (line) =>
            line.child(agentLabel(footerAge, t.muted, true).tooltip(ageTooltip)),
          )
          .when(!isCompact && isEvent, (line) =>
            line.child(snoozeButton(view, item, isSnoozed, t)),
          ),
      ),
    )
    .when(details.length > 0, (el) =>
      el.child(
        div()
          .w_full()
          .text_size(TYPE.meta)
          .text_color(t.muted)
          .whitespace_normal()
          .line_height("16px")
          .child(details.join(" · ")),
      ),
    )
    .when(isSelected && Array.isArray(item.subAgents) && item.subAgents.length > 0, (el) =>
      el.children(renderSubAgentLines(item, t)),
    )
    .when(isSelected && !isSnoozed && Boolean(timing.lifetimeDetail), (el) =>
      el.child(
        div()
          .w_full()
          .text_size(TYPE.meta)
          .text_color(t.muted)
          .whitespace_normal()
          .line_height("16px")
          .child(timing.lifetimeDetail),
      ),
    )
    .when(Boolean(branch), (el) =>
      el.child(
        h_flex()
          .w_full()
          .items_center()
          .gap(6)
          .text_color(t.muted)
          .tooltip(branch)
          .child(svg("mods/workspace-chrome/git-branch.svg").size(13).flex_none())
          .child(div().flex_1().min_w(0).truncate().text_size(TYPE.meta).child(branch)),
      ),
    );

  return row.child(card).child(
    drawer(view, "actions-" + item.key, isSelected ? view.inspectorHeight || 84 : 0).when(
      isSelected,
      (el) =>
        el.child(
          renderAgentInspector(view, t, item)
            .flex_none()
            .on_size_change(({ height }, cx) => {
              const next = Math.ceil(height / (Number(settings().zoom) || 1));
              if (!(next > 0) || next === view.inspectorHeight) return;
              view.inspectorHeight = next;
              cx.notify();
            }),
        ),
    ),
  );
}
