// Shared GPUI styling constants and widget builders for the `ork` panel mod.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, Input, Toggle, v_flex } from "gpui-base";
import { div, image, svg } from "gpui-kit";
import { checking, closeOverlay, focused, window as herdrWindow, layout, settings, shared, terminals, theme } from "herdr";

import { hasUsageDock } from "./shared/block-visibility.js";
import { ampMonoFont } from "./shared/amp-palette.js";
import { coordinationBar, renderCoordination } from "./shared/coordination.js";
import { refreshWhenShown } from "./shared/controller.js";
import { activeTerminal, summarizeCounts } from "./shared/model.js";
import { activeUsage } from "./shared/quota-live.js";

export const TYPE = Object.freeze({ title: 14, body: 13, meta: 12 });
export const GUTTER = 10;
export const CONTROL_HEIGHT = 28;
export const BAR_HEIGHT = 40;
export const DRAWER_MS = 145;

export function renderHarnessIcon(iconPath, tint, size, color) {
  if (!iconPath) return div().size(size).flex_none();
  return tint
    ? svg(iconPath).size(size).flex_none().text_color(color)
    : image(iconPath).size(size).flex_none();
}

export function monoFontFamily() {
  return ampMonoFont(settings(), shared);
}

export function control(id, t) {
  return Button.new(id)
    .tab_stop(true)
    .cursor_pointer()
    .focus((style) =>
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
  const highlight = primary && !disabled;
  return control(id, t)
    .disabled(disabled)
    .tab_stop(!disabled)
    .flex()
    .items_center()
    .justify_center()
    .gap("4px")
    .px(7)
    .h(CONTROL_HEIGHT)
    .flex_none()
    .rounded(6)
    .border_1()
    .border_color(highlight ? t.accent : t.border)
    .bg(highlight ? t.accent : t.raised)
    .text_color(highlight ? t.background : t.foreground)
    .when(disabled, (el) => el.text_color(t.dim))
    .text_size(TYPE.body)
    .font_weight(primary ? 600 : 500)
    .hover((el) => el.bg(t.selected).text_color(t.foreground))
    .on_mouse_down("left", (_ev, cx) => cx.stop_propagation())
    .on_click((ev, cx) => {
      cx.stop_propagation();
      onClick(ev, cx);
    })
    .child(childContent);
}

export function iconButton(id, icon, label, t, onClick, isDisabled = false) {
  return control(id, t)
    .size(CONTROL_HEIGHT)
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .rounded(6)
    .accessibility_label(label)
    .tooltip(label)
    .disabled(isDisabled)
    .tab_stop(!isDisabled)
    .text_color(isDisabled ? t.accent : t.muted)
    .hover((el) => el.bg(t.hover).text_color(t.foreground))
    .on_click((event, cx) => {
      cx.stop_propagation();
      onClick(event, cx);
    })
    .child(svg("mods/" + icon + ".svg").size(15));
}

export function choice(t, id, label, action, isSelected = false) {
  return control(id, t)
    .flex()
    .w_full()
    .h(CONTROL_HEIGHT)
    .justify_start()
    .flex_none()
    .px(6)
    .items_center()
    .rounded(5)
    .text_size(TYPE.body)
    .text_color(isSelected ? t.accent : t.foreground)
    .hover((style) => style.bg(t.hover))
    .accessibility_label(label)
    .on_click((_ev, cx) => action(cx))
    .child(div().min_w(0).truncate().child((isSelected ? "✓ " : "") + label));
}

export function agentLabel(text, color, isTime = false) {
  return div()
    .flex_none()
    .text_size(TYPE.meta)
    .text_color(color)
    .when(!isTime, (el) => el.font_semibold())
    .when(Boolean(text), (el) =>
      el
        .flex()
        .items_center()
        .h(18)
        .px(5)
        .rounded(4)
        .bg(color + (isTime ? "10" : "0a"))
        .border_1()
        .border_color(color + (isTime ? "2b" : "50")),
    )
    .child(text);
}

export function renderInput(view, input, t) {
  return Input.new(input)
    .flex_1()
    .min_w(0)
    .h(CONTROL_HEIGHT)
    .px(7)
    .py(4)
    .rounded(6)
    .bg(t.input)
    .border_1()
    .border_color(view.focusedInput === input ? t.accent : t.border)
    .text_color(t.foreground)
    .text_size(TYPE.body);
}

export function drawer(view, id, height) {
  return v_flex()
    .id(id)
    .w_full()
    .flex_none()
    .overflow_hidden()
    .h(height)
    .when(!view.reduceMotion, (el) =>
      el.transition("height", { duration: DRAWER_MS, easing: "ease-in-out" }),
    );
}

export function renderHeader(view, t, counts) {
  const refreshing = view.isFetchingQuota || view.isRefreshing;
  const label = view.mode === "usage" ? "Refresh agents and usage (R)" : "Refresh agents (R)";
  return h_flex()
    .w_full()
    .flex_none()
    .h(BAR_HEIGHT)
    .px(GUTTER)
    .gap(5)
    .items_center()
    .child(
      div()
        .text_size(TYPE.title)
        .font_semibold()
        .child(counts.total === 1 ? "1 agent" : counts.total + " agents"),
    )
    .when(Boolean(counts.blocked || counts.working), (el) =>
      el.child(
        div()
          .min_w(0)
          .truncate()
          .text_size(TYPE.meta)
          .text_color(counts.blocked ? t.blocked : t.muted)
          .child(
            counts.blocked ? "· " + counts.blocked + " waiting" : "· " + counts.working + " active",
          ),
      ),
    )
    .child(div().flex_1())
    .child(
      iconButton(
        "ork-refresh",
        refreshing ? "workspace-chrome/clock" : "ork/refresh",
        refreshing ? "Updating…" : label,
        t,
        (_e, cx) =>
          view.refreshSoon(cx, {
            forceQuota: view.isUsageOpen ? view.isUsageOpen() : view.mode === "usage",
          }),
        refreshing,
      ),
    )
    .child(
      view.overlayId
        ? iconButton("ork-close", "workspace-chrome/x", "Close desk", t, () =>
            closeOverlay(view.overlayId),
          )
        : iconButton("ork-float", "ork/pop-out", "Open floating desk", t, () =>
            view.openFloatingDesk(),
          ),
    );
}

export function renderUsageToggle(view, t) {
  const isOpen = view.mode === "usage";
  const focus = focused();
  const address = activeTerminal(focus);
  const term = terminals().find((item) => item.address === address);
  const summary = activeUsage(term, view.quotaRaw, view.statusData);
  const hint = (isOpen ? "Collapse" : "Expand") + " usage · " + summary.hint;
  const toggle = Toggle.new("usage-toggle")
    .pressed(isOpen)
    .track_focus(view.drawerFocus)
    .tab_stop(true)
    .accessibility_label(hint)
    .cursor_pointer()
    .flex()
    .items_center()
    .w_full()
    .h(BAR_HEIGHT)
    .flex_none()
    .bg(t.raised)
    .text_color(t.foreground)
    .border_t_1()
    .border_color(t.border)
    .focus((style) => style.border_2().border_color(t.accent))
    .on_change((next, cx) => view.toggleUsage(next, cx))
    .child(
      h_flex()
        .id("usage-hover")
        .flex_1()
        .min_w(0)
        .h(CONTROL_HEIGHT)
        .items_center()
        .gap(8)
        .mx(4)
        .px(GUTTER - 4)
        .rounded(6)
        .hover((style) => style.bg(t.selected))
        .child(div().text_size(TYPE.title).font_semibold().child("Usage"))
        .child(
          div()
            .flex_1()
            .min_w(0)
            .truncate()
            .text_size(TYPE.meta)
            .text_color(summary.warning ? t.blocked : t.muted)
            .child(isOpen ? "" : summary.label),
        )
        .child(
          div()
            .flex_none()
            .text_size(TYPE.body)
            .font_semibold()
            .text_color(t.accent)
            .child(
              svg("mods/workspace-chrome/chevron-" + (isOpen ? "down" : "right") + ".svg").size(15),
            ),
        ),
    );
  return div().flex_none().w_full().h(BAR_HEIGHT).tooltip(hint).child(toggle);
}

export function renderOrkRoot(view, cx, renderInboxFn, renderQuotaFn) {
  if (!checking()) refreshWhenShown(view, cx, herdrWindow()?.visible !== false);

  if (view.peekTerminal && focused()?.terminal === view.peekTerminal && !focused()?.pane) {
    view.peekTimer?.cancel?.();
    view.peekTerminal = "";
  }
  const t = theme();
  const showUsage = !hasUsageDock(layout());
  if (!showUsage && view.mode === "usage") view.mode = "agents";
  const controls = { control, iconButton, GUTTER, TYPE, renderQuietButton };
  const inbox = view.coordination ? null : view.inbox();
  if (inbox && !view.deskAction) view.followFocus(inbox);
  const selected = inbox && view.inboxSelection(inbox);
  const drawerHeight = Math.round(view.deckHeight * (selected ? 0.5 : 0.6));

  return v_flex()
    .id("ork").font_family(monoFontFamily())
    .size_full()
    .min_h(0)
    .overflow_hidden()
    .bg(view.isBare ? t.chrome : t.surface)
    .text_color(t.foreground)
    .text_size(TYPE.body)
    .track_focus(view.focusHandle)
    .tab_stop(true)
    .focus((style) => style.border_1().border_color(t.accent))
    .on_key_down((ev, keyCx) => view.handleKeyDown(ev, keyCx))
    .when(view.isBare || view.coordination || view.deskAction, (el) => el.child(coordinationBar(view, t, controls)))
    .when(Boolean(inbox) && !view.deskAction, (el) => el.child(renderHeader(view, t, summarizeCounts(inbox.rows))))
    .when(view.statusFailed && !view.coordination, (el) =>
      el.child(
        div()
          .px(GUTTER)
          .pb(4)
          .text_size(TYPE.meta)
          .text_color(t.blocked)
          .child("Couldn’t refresh Orkest · agent data may be stale"),
      ),
    )
    .when(Boolean(view.peekTerminal && selected?.terminal !== view.peekTerminal), (el) =>
      el.child(
        div()
          .px(GUTTER)
          .pb(4)
          .text_size(TYPE.meta)
          .text_color(t.muted)
          .child("Opening live preview…"),
      ),
    )
    .child(
      view.bannerText
        ? h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(6)
            .px(GUTTER)
            .py("5px")
            .bg(t.raised)
            .border_b_1()
            .border_color(t.border)
            .child(
              div()
                .flex_1()
                .min_w(0)
                .whitespace_normal()
                .line_height("16px")
                .text_size(TYPE.meta)
                .text_color(view.bannerLevel === "blocked" ? t.blocked : t.muted)
                .tooltip(view.bannerText)
                .child(view.bannerText),
            )
            .child(
              iconButton(
                "banner-dismiss",
                "workspace-chrome/x",
                "Dismiss",
                t,
                (_e, dismissCx) => {
                  view.bannerText = "";
                  dismissCx.notify();
                },
              ),
            )
        : div(),
    )
    .child(
      v_flex()
        .id("desk-body")
        .w_full()
        .flex_1()
        .min_h(0)
        .overflow_hidden()
        .on_size_change(({ height, width }, sizeCx) => {
          const zoom = Number(settings().zoom) || 1;
          view.deckHeight = Math.floor(height / zoom);
          view.deckWidth = Math.floor(width / zoom);
          sizeCx.notify();
        })
        .child(v_flex().flex_1().min_h(0).overflow_hidden().child(
          inbox ? renderInboxFn(view, t, inbox) : renderCoordination(view, t, controls),
        ))
        .when(showUsage, (body) => body.child(
          drawer(view, "usage-drawer", view.mode === "usage" ? drawerHeight : 0)
            .bg(t.surface)
            .when(view.mode === "usage" || Boolean(view.drawerExit), (el) =>
              el.child(
                v_flex()
                  .w_full()
                  .flex_none()
                  .h(drawerHeight)
                  .border_t(2)
                  .border_color(t.border)
                  .child(renderQuotaFn(view, t)),
              ),
            ),
        ))
    )
    .when(showUsage, (el) => el.child(renderUsageToggle(view, t)));
}
