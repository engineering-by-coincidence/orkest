// Sub-agent continuous tree rail overlay, metadata line, snooze button, and expanded spec strip for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";

import {
  ampTokens,
  etched,
  iconButton,
  renderQuietButton,
  SNOOZES_STORAGE_KEY,
} from "./amp-widgets.js";
import { parseJsonSafe } from "./shared/controller.js";

export function renderMetadata(t, location, model, context, tight) {
  const ar = ampTokens().agentRow || { metaSize: 10 };
  return v_flex().flex_1().min_w(0).gap(2).tooltip(context).text_size(ar.metaSize)
    .text_color(t.muted).child(
      etched(
        h_flex().w_full().items_center().gap(tight ? 4 : 6).when(location.length > 0, (line) =>
            line.children([
              svg("mods/workspace-chrome/git-branch.svg").size(11).flex_none(),
              div().min_w(0).truncate().font_medium().child(location.join(" / ")),
            ]),
          ).when(Boolean(location.length > 0 && model), (line) =>
            line.child(div().flex_none().opacity(0.45).child("·")),
          ).when(Boolean(model), (line) =>
            line.child(div().min_w(38).truncate().child(model.toUpperCase())),
          ),
      ),
    );
}

export function snoozeButton(view, item, restore, t) {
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

export function renderSubTreeOverlay(treeLines, pxPanel, treeLeadPx, treeStepPx, borderColor) {
  return div().absolute().top(0).bottom(0).left(pxPanel + treeLeadPx)
    .w(treeLines.length * treeStepPx).children(
      treeLines.flatMap((line, lineIdx) => {
        if (!line) return [];
        const x = lineIdx * treeStepPx;
        const segments = [];
        if (line === "│" || line === "├") {
          segments.push(div().absolute().top(0).bottom(0).left(x).w(1.5).bg(borderColor));
        }
        if (line === "├") {
          segments.push(
            div().absolute().top(10).left(x).w(9).h(6).border_l(1.5).border_b(1.5).rounded_bl(4)
              .border_color(borderColor),
          );
        } else if (line === "└") {
          segments.push(
            div().absolute().top(0).left(x).w(9).h(16).border_l(1.5).border_b(1.5).rounded_bl(5)
              .border_color(borderColor),
          );
        }
        return segments;
      }),
    );
}

export function renderExpandedSpecBar(
  { branch, contentInset, details, isSelected, isSnoozed, timing },
  p,
  tk,
  ar,
) {
  const specItems = [];
  if (branch) specItems.push({ icon: "git-branch", text: branch, tip: `Branch: ${branch}` });
  for (const d of details) specItems.push({ text: String(d).toUpperCase(), tip: d });
  if (isSelected && !isSnoozed && timing.lifetimeDetail) {
    specItems.push({
      text: String(timing.lifetimeDetail).replace(/^Lifetime\s+/iu, "UP ").toUpperCase(),
      tip: timing.lifetimeDetail,
    });
  }
  return div().w_full().pl(contentInset).pt(2).child(
      h_flex().relative().w_full().min_h(22).px(7).py(3.5).flex_wrap().items_center().gap_x(7)
        .gap_y(3).rounded(tk.radius.md).border_1().border_color(p.vfdCellBorder).bg(p.lcdSlotBg)
        .children(
          specItems.map((spec, idx) =>
            h_flex().flex_initial().min_w(0).items_center().gap(4).tooltip(spec.tip)
              .when(idx > 0, (s) =>
                s.child(
                  div().flex_none().text_size(ar.badgeSize).text_color(p.lcdUnitIdle)
                    .opacity(0.6).child("·"),
                ),
              ).when(Boolean(spec.icon), (s) =>
                s.child(
                  svg(`mods/workspace-chrome/${spec.icon}.svg`).size(10).flex_none()
                    .text_color(p.lcdUnitIdle),
                ),
              ).child(
                etched(
                  div().min_w(0).truncate().text_size(ar.badgeSize).font_medium()
                    .text_color(idx === 0 && spec.icon ? p.lcdInkFocus : p.lcdUnitFocus)
                    .child(spec.text),
                ),
              ),
          ),
        ),
    );
}
