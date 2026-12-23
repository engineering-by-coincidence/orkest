// Shared Winamp panel widgets, buttons, inputs, disclosures, and brushed header bar for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, Input, v_flex } from "gpui-base";
import { div, image, svg } from "gpui-kit";
import { closeOverlay, settings, shared, spaces } from "herdr";

import {
  ampMonoFont,
  resolveAmpPalette,
  resolveAmpTokens,
} from "./shared/amp-palette.js";
import { ampBrushedBg, ampCountBadge, ampExtrudedBevel } from "./shared/amp-ui.js";

export const TYPE = Object.freeze({ title: 14, body: 13, meta: 12 });
export const GUTTER = 10;
export const CONTROL_HEIGHT = 28;
export const BAR_HEIGHT = 35;
export const DRAWER_MS = 145;

export const GROUPS_STORAGE_KEY = "ork-amp.groups";
export const FOLDED_HELPERS_KEY = "ork-amp.foldedHelpers";
export const SNOOZES_STORAGE_KEY = "ork-amp.snoozes";

export function ampTokens() {
  return resolveAmpTokens(shared);
}

export function ampPal(t) {
  return resolveAmpPalette(t, settings(), shared);
}

export function monoFontFamily() {
  return ampMonoFont(settings(), shared);
}

export function etched(el) {
  const mono = monoFontFamily();
  return mono ? el.font_family(mono) : el;
}

export function renderHarnessIcon(iconPath, tint, size, color) {
  if (!iconPath) return div().size(size).flex_none();
  return tint
    ? svg(iconPath).size(size).flex_none().text_color(color)
    : image(iconPath).size(size).flex_none();
}

export function renderDisclosureChevron(view, id, isOpen, color, size = 13) {
  if (view.reduceMotion) {
    return svg(
      isOpen
        ? "mods/workspace-chrome/chevron-down.svg"
        : "mods/workspace-chrome/chevron-right.svg",
    ).size(size).flex_none().text_color(color);
  }
  const motion = ampTokens().motion;
  const opts = { duration: motion.fast, easing: motion.easingInOut };
  return div().relative().size(size).flex_none().child(
      svg("mods/workspace-chrome/chevron-right.svg").id(`${id}-closed`).absolute().top(0)
        .left(0).size(size).text_color(color).opacity(isOpen ? 0 : 1)
        .transition("opacity", opts),
    ).child(
      svg("mods/workspace-chrome/chevron-down.svg").id(`${id}-open`).absolute().top(0).left(0)
        .size(size).text_color(color).opacity(isOpen ? 1 : 0).transition("opacity", opts),
    );
}

export function control(id, t) {
  return Button.new(id).tab_stop(true).cursor_pointer().focus((style) =>
      style.bg(t.selected).text_color(t.foreground).border_2().border_color(t.accent),
    );
}

export function renderQuietButton(
  id,
  childContent,
  t,
  onClick,
  { primary = false, disabled = false } = {},
) {
  const p = ampPal(t);
  const highlight = primary && !disabled;
  return control(id, t).disabled(disabled).tab_stop(!disabled).relative().overflow_hidden()
    .flex().items_center().justify_center().gap("4px").px(7).h(CONTROL_HEIGHT).flex_none()
    .rounded(2).border_1().border_color(highlight ? t.accent : p.switchBorder)
    .bg(highlight ? t.accent : p.switchBg)
    .text_color(highlight ? t.accent_foreground || t.background : t.foreground)
    .when(disabled, (el) => el.text_color(t.dim)).font_family(monoFontFamily()).text_size(10)
    .font_weight(600)
    .hover((el) => el.bg(t.hover).text_color(t.foreground).border_color(p.rowHoverBorder))
    .on_mouse_down("left", (_ev, cx) => cx.stop_propagation()).on_click((ev, cx) => {
      cx.stop_propagation();
      onClick(ev, cx);
    }).when(!disabled && !highlight, (el) => el.child(ampExtrudedBevel(p))).child(childContent);
}

export function iconButton(id, icon, label, t, onClick, isDisabled = false) {
  return control(id, t).size(CONTROL_HEIGHT).flex_none().flex().items_center().justify_center()
    .rounded(2).accessibility_label(label).tooltip(label).disabled(isDisabled)
    .tab_stop(!isDisabled).text_color(isDisabled ? t.accent : t.dim)
    .hover((el) => el.bg(t.hover).text_color(t.foreground)).on_click((event, cx) => {
      cx.stop_propagation();
      onClick(event, cx);
    }).child(svg("mods/" + icon + ".svg").size(14));
}

export function choice(t, id, label, action, isSelected = false) {
  return control(id, t).flex().w_full().h(CONTROL_HEIGHT).justify_start().flex_none().px(6)
    .items_center().rounded(5).text_size(TYPE.body)
    .text_color(isSelected ? t.accent : t.foreground).hover((style) => style.bg(t.hover))
    .accessibility_label(label).on_click((_ev, cx) => action(cx)).child(
      div().min_w(0).truncate().child((isSelected ? "✓ " : "") + label),
    );
}

export function renderInput(view, input, t) {
  const p = ampPal(t);
  return Input.new(input).flex_1().min_w(0).h(CONTROL_HEIGHT).px(7).py(4).rounded(2).bg(p.lcdBg)
    .border_1().border_color(view.focusedInput === input ? p.lcdPeak : p.countBorder)
    .font_family(monoFontFamily()).text_color(p.lcdInkFocus).text_size(11.5);
}

export function drawer(view, id, height, open = height > 0) {
  const motion = ampTokens().motion;
  return v_flex().id(id).w_full().flex_none().overflow_hidden()
    .when(height != null, (el) => el.h(height)).opacity(open ? 1 : 0)
    .when(!view.reduceMotion, (el) =>
      el.transition("height", { duration: motion.normal, easing: motion.easingInOut })
        .transition("opacity", { duration: motion.normal, easing: motion.easing }),
    );
}

export function agentLabel(text, color, isTime = false) {
  if (!text) return div();
  const ar = ampTokens().agentRow || { badgeSize: 9.5 };
  const display = isTime ? text : String(text).toUpperCase();
  if (isTime) {
    return etched(
      div().flex_none().text_size(ar.badgeSize).font_medium().text_color(color).child(display),
    );
  }
  return h_flex().flex_none().items_center().gap(4)
    .child(div().size(4.5).flex_none().rounded_full().bg(color)).child(
      etched(
        div().text_size(ar.badgeSize).font_semibold().text_color(color).child(display),
      ),
    );
}

export function renderHeader(view, t, counts) {
  const p = ampPal(t);
  const list = spaces();
  const activeSp = view.activeSpace();
  const scope = view.scopeId ? list.find((space) => space.id === view.scopeId) : activeSp;
  const isPinnedOther = Boolean(!view.allSpaces && view.scopeId && view.scopeId !== activeSp?.id);
  const name = view.allSpaces ? "All spaces" : scope?.name || "No space";
  const refreshing = view.isFetchingQuota || view.isRefreshing;
  const label = view.mode === "usage" ? "Refresh agents and usage (R)" : "Refresh agents (R)";

  return h_flex().relative().w_full().flex_none().h(ampTokens().header.panelBarHeight)
    .px(GUTTER).gap(6).items_center().border_b_1().border_color(t.border)
    .child(ampBrushedBg(p.barTop, p.barBot)).child(
      etched(
        div().flex_none().text_size(10.5).font_semibold().text_color(p.sectionLabel)
          .child("AGENTS"),
      ),
    ).child(ampCountBadge(counts.total, p.lcdPeak, p, monoFontFamily()))
    .child(div().w(1).h(16).flex_none().bg(t.border)).child(
      control("space", t).flex_1().min_w(0).h(ampTokens().control.compactHeight).px(4).gap(5)
        .rounded(2).flex().items_center().hover((s) => s.bg(t.hover)).tooltip(
          isPinnedOther
            ? `Showing ${name} · click to switch space`
            : `${name} · click to pick a space`,
        ).accessibility_label(`Space scope: ${name}`).on_click((_ev, cx) => {
          const isClosing = view.menu === "space";
          view.menuClosing?.cancel?.();
          view.menuClosing = null;
          if (isClosing && !view.reduceMotion && cx?.timer) {
            view.menuClosing = cx.timer.after(ampTokens().motion.normal + 25, (endCx) => {
              view.menuClosing = null;
              endCx.notify();
            });
          }
          view.showMission = false;
          view.menu = isClosing ? "" : "space";
          cx.notify();
        }).when(isPinnedOther, (el) =>
          el.child(div().size(5).flex_none().rounded_full().bg(t.accent)),
        ).child(
          etched(
            div().min_w(0).truncate().text_size(12).font_medium().text_color(t.foreground)
              .child(name),
          ),
        ).child(
          svg("mods/workspace-chrome/chevron-down.svg").size(12).flex_none()
            .text_color(view.menu === "space" ? t.accent : t.muted),
        ),
    ).child(
      iconButton(
        "ork-refresh",
        refreshing ? "workspace-chrome/clock" : "ork-amp/refresh",
        refreshing ? "Updating…" : label,
        t,
        (_e, cx) =>
          view.refreshSoon(cx, {
            forceQuota: view.isUsageOpen ? view.isUsageOpen() : view.mode === "usage",
          }),
        refreshing,
      ),
    ).child(
      view.overlayId
        ? iconButton("ork-close", "workspace-chrome/x", "Close desk", t, () =>
            closeOverlay(view.overlayId),
          )
        : iconButton("ork-float", "ork-amp/pop-out", "Open floating desk", t, () =>
            view.openFloatingDesk(),
          ),
    ).child(div().w(1).h(16).flex_none().bg(t.border)).child(
      control("mission", t).size(23).flex_none().flex().items_center().justify_center()
        .rounded(3).bg(t.accent).text_color(t.accent_foreground || t.background)
        .hover((el) => el.bg(t.foreground).text_color(t.background))
        .tooltip(view.showMission ? "Close new agent" : "New agent")
        .accessibility_label(view.showMission ? "Close new agent" : "New agent")
        .on_click((_ev, cx) => {
          if (view.showMission) {
            view.showMission = false;
            view.menu = "";
          } else {
            view.openNewAgentForm(view.allSpaces ? null : scope);
          }
          cx.notify();
        }).child(
          svg(
            view.showMission
              ? "mods/workspace-chrome/x.svg"
              : "mods/workspace-chrome/plus.svg",
          ).size(15),
        ),
    );
}
