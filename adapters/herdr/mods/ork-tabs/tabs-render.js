// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Element-tree helpers for `ork-tabs`: overflow menu, tab slot, fade, and dock panel controls.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { Background, div, image, PathBuilder, svg } from "gpui-kit";
import { closeOverlay, openOverlay, props, run, settings, spaces } from "herdr";

import { tabLabel, tabLabelMaxWidth } from "./shared/sidebar.js";
import { confirmedPanes } from "./shared/restored.js";
import { attentionGlow } from "./shared/attention.js";

export const TAB_HEIGHT = 35;

export function renderTabIconButton(
  id,
  iconEl,
  btnLabel,
  action,
  t,
  stop,
  isRound = false,
  size = isRound ? 22 : 28,
) {
  return div()
    .id(id)
    .size(size)
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .rounded(isRound ? size / 2 : 6)
    .when(isRound, (el) => el.bg(t.raised))
    .text_color(t.muted)
    .hover((s) => s.bg(t.hover).text_color(t.foreground))
    .accessibility_label(btnLabel)
    .tooltip(btnLabel)
    .on_mouse_down("left", stop)
    .on_click(action)
    .child(iconEl);
}

export function renderRightControls(view, ctx) {
  const {
    body,
    enabled,
    hasPanelIcons,
    hasPanelLabels,
    isCompact,
    isWindows,
    orkSummary,
    panel,
    space,
    stop,
    t,
    win,
  } = ctx;

  const panelButton = (id, btnLabel, iconPath, dotColor = null) => {
    const hint = id === "ork" ? orkSummary.hint : btnLabel;
    const isOn = Boolean(panel && !panel.hidden && body?.active === id);
    return h_flex()
      .id(`panel-${id}`)
      .h(28)
      .px(9)
      .gap(6)
      .flex_none()
      .items_center()
      .rounded(7)
      .accessibility_label(hint)
      .when(!hasPanelLabels || hint !== btnLabel, (el) => el.tooltip(hint))
      .text_size(12.5)
      .when(isOn, (el) => el.bg(t.selected))
      .text_color(isOn ? t.foreground : t.muted)
      .hover((s) => s.bg(t.hover))
      .on_mouse_down("left", stop)
      .on_click((_e, clickCx) => view.choosePanel(space, isOn ? null : id, clickCx))
      .when(id === "ork" && orkSummary.hasBlocked, (el) => el.relative().child(attentionGlow(t.blocked, 7)))
      .child(svg(iconPath).size(14).when(id === "ork" && isOn, (el) => el.text_color(t.accent)))
      .when(hasPanelLabels, (el) => el.child(btnLabel))
      .when(Boolean(dotColor), (el) => el.child(div().size(6).rounded_full().bg(dotColor)));
  };

  const orkDot = orkSummary.hasBlocked ? t.blocked : orkSummary.waiting ? t.accent : null;

  const windowIcon = (name) =>
    svg(`mods/tabs/win-${name}.svg`).size(isWindows && !isCompact ? 16 : 14);
  let captionSize = 22;
  if (isCompact) captionSize = 20;
  else if (isWindows) captionSize = 28;

  return h_flex()
    .h(TAB_HEIGHT)
    .self_end()
    .flex_none()
    .items_center()
    .gap(2)
    .when(hasPanelIcons && enabled.includes("ork"), (el) =>
      el.child(panelButton("ork", "Orkest", "mods/ork/ork.svg", orkDot)),
    )
    .when(hasPanelIcons && enabled.includes("files"), (el) =>
      el.child(panelButton("files", "Files", "mods/files/file.svg")),
    )
    .when(hasPanelIcons && enabled.includes("changes"), (el) =>
      el.child(panelButton("changes", "Changes", "mods/changes/changes.svg")),
    )
    .when(Boolean(win?.buttons), (el) =>
      el.child(
        h_flex()
          .ml(isCompact ? 0 : 14)
          .gap(isCompact ? 4 : 8)
          .flex_none()
          .child(
            renderTabIconButton(
              "minimize",
              windowIcon("min"),
              "Minimize",
              () => run("window.minimize"),
              t,
              stop,
              !isWindows,
              captionSize,
            ),
          )
          .child(
            renderTabIconButton(
              "maximize",
              windowIcon(win.maximized ? "restore" : "max"),
              win.maximized ? "Restore" : "Maximize",
              () => run("window.maximize"),
              t,
              stop,
              !isWindows,
              captionSize,
            ),
          )
          .child(
            renderTabIconButton(
              "close-window",
              windowIcon("close"),
              "Close window",
              () => run("window.close"),
              t,
              stop,
              !isWindows,
              captionSize,
            ),
          ),
      ),
    );
}

export function renderHiddenTabsMenu(view, t) {
  const close = () => closeOverlay(props().overlay);
  const allPanes = confirmedPanes();
  const tabs = (spaces().find((s) => s.active)?.tabs ?? []).filter((tab) =>
    view.menu.ids.includes(tab.id),
  );
  const pick = (tab) => {
    close();
    run("tab.select", { id: tab.id });
  };
  return v_flex()
    .id("hidden-tabs")
    .track_focus(view.menu.focus)
    .w_full()
    .min_h(0)
    .p(5)
    .bg(t.popover)
    .text_size(12.8)
    .when(tabs.length > 9, (el) =>
      el.h(300).overflow_y_scrollbar().mode("hover").track_scroll(view.menu.scroll),
    )
    .on_key_down((event, keyCx) => {
      if (event.key === "escape") {
        close();
      } else if ((event.key === "up" || event.key === "down") && tabs.length > 0) {
        view.menu.at = (view.menu.at + (event.key === "down" ? 1 : tabs.length - 1)) % tabs.length;
        if (tabs.length > 9) view.menu.scroll.scroll_to_item(view.menu.at);
      } else if (event.key === "enter") {
        const currentTab = tabs.at(view.menu.at);
        if (currentTab) pick(currentTab);
      } else {
        return;
      }
      keyCx.stop_propagation();
      keyCx.notify();
    })
    .children(
      tabs.map((tab, idx) => {
        const lead =
          allPanes.find((p) => p.tab === tab.id && p.program?.agent) ??
          allPanes.find((p) => p.tab === tab.id);
        const program = lead?.program;
        return h_flex()
          .id(`hidden-tab-${tab.id}`)
          .h(31)
          .px(8)
          .gap(9)
          .rounded(7)
          .items_center()
          .flex_none()
          .text_color(t.foreground)
          .when(idx === view.menu.at, (el) => el.bg(t.selected))
          .hover((s) => s.bg(t.hover))
          .cursor_pointer()
          .on_click(() => pick(tab))
          .child(
            div()
              .size(14)
              .flex_none()
              .when(Boolean(program?.icon), (el) =>
                el.child(
                  program.tint
                    ? svg(program.icon).size(14).text_color(t.muted)
                    : image(program.icon).size(14),
                ),
              ),
          )
          .child(div().flex_1().min_w(0).truncate().child(tabLabel(tab, lead)))
          .when(tab.status === "working", (el) =>
            el.child(
              svg("mods/workspace-chrome/spinner.svg")
                .size(12)
                .flex_none()
                .text_color(t.working)
                .spin(900),
            ),
          )
          .when(tab.status === "blocked" || tab.status === "done", (el) =>
            el.child(div().size(6).rounded(3).flex_none().bg(t[tab.status])),
          );
      }),
    );
}

export function renderTabSlot(view, tabInfo, idx, ctx) {
  const {
    active,
    allPanes,
    closeInk,
    isCompact,
    isNarrowTab,
    sheetColor,
    sheetInk,
    shown,
    space,
    stop,
    t,
    tabWidth,
  } = ctx;
  const lead =
    allPanes.find((p) => p.tab === tabInfo.id && p.program?.agent) ??
    allPanes.find((p) => p.tab === tabInfo.id);
  const program = lead?.program;
  const name = tabLabel(tabInfo, lead);
  const hasProgramSheet = Boolean(tabInfo.active && sheetColor);
  const ink = tabInfo.active ? sheetInk ?? t.foreground : t.muted;
  const shouldSqueeze = Boolean(tabInfo.active && isNarrowTab);
  const labelMaxW = tabLabelMaxWidth(tabWidth, shown.length, tabInfo.active, isCompact, shouldSqueeze);
  const foot = (side) =>
    svg(`mods/ork-tabs/foot-${side}.svg`)
      .size(9)
      .absolute()
      .bottom(0)
      .text_color(sheetColor ?? t.background);

  const tabEl = h_flex()
    .id(`tab-${tabInfo.id}`)
    .h(TAB_HEIGHT)
    .px(shouldSqueeze ? 4 : 13)
    .gap(shouldSqueeze ? 4 : 7)
    .rounded_t(9)
    .items_center()
    .flex_none()
    .text_size(12.5)
    .tooltip(name)
    .when(tabInfo.active, (el) =>
      el
        .bg(sheetColor ?? t.background)
        .font_medium()
        .when(Number.isFinite(tabWidth), (inner) =>
          inner.max_w(Math.max(0, tabWidth - (isCompact ? 0 : 18))),
        ),
    )
    .when(!hasProgramSheet, (el) => el.hover((s) => s.bg(t.hover)))
    .text_color(ink)
    .on_mouse_down("left", (event, downCx) => {
      downCx.stop_propagation();
      view.pressed = tabInfo.id;
      if (event.click_count === 2) run("tab.rename", { id: tabInfo.id });
    })
    .on_mouse_up("left", () => {
      const from = view.pressed;
      view.pressed = null;
      if (from && from !== tabInfo.id && shown.some((item) => item.id === from)) {
        run("tab.move", { id: from, index: idx + 1 });
      } else {
        run("tab.select", { id: tabInfo.id });
      }
    })
    .on_mouse_down("right", (_e, rightCx) => {
      rightCx.stop_propagation();
      openOverlay({
        mod: "menu",
        kind: "popup",
        width: 200,
        props: { tab: "tab", target: { id: tabInfo.id, space: space.id } },
      });
    })
    .when(Boolean(program?.icon), (el) =>
      el.child(
        div()
          .flex_none()
          .opacity(tabInfo.active ? 1 : 0.6)
          .child(
            program.tint
              ? svg(program.icon).size(14).text_color(ink)
              : image(program.icon).size(14),
          ),
      ),
    )
    .child(div().min_w(0).max_w(labelMaxW).truncate().child(name))
    .when(!shouldSqueeze && Boolean(tabInfo.zoomed), (el) =>
      el.child(svg("mods/pane/unzoom.svg").size(12).flex_none().text_color(t.accent)),
    )
    .when(!shouldSqueeze && tabInfo.status === "working", (el) =>
      el.child(
        svg("mods/workspace-chrome/spinner.svg")
          .size(12)
          .flex_none()
          .text_color(t.working)
          .spin(900),
      ),
    )
    .when(!shouldSqueeze && (tabInfo.status === "blocked" || tabInfo.status === "done"), (el) =>
      el.child(div().size(6).rounded(3).bg(t[tabInfo.status])),
    )
    .when(tabInfo.active && !shouldSqueeze, (el) =>
      el.child(
        div()
          .id(`close-${tabInfo.id}`)
          .flex_none()
          .text_color(closeInk ?? t.dim)
          .hover((s) => s.text_color(ink))
          .accessibility_label("Close tab")
          .tooltip("Close tab")
          .on_mouse_down("left", stop)
          .on_click((_e, closeCx) => {
            closeCx.stop_propagation();
            run("tab.close", { id: tabInfo.id });
          })
          .child(svg("mods/pane/close.svg").size(12)),
      ),
    );

  return h_flex()
    .id(`tab-slot-${tabInfo.id}`)
    .relative()
    .h(TAB_HEIGHT)
    .items_start()
    .flex_none()
    .when(tabInfo.active && !isCompact, (el) => el.px(9))
    .on_size_change((size, sizeCx) => {
      view.widths.set(tabInfo.id, size.width / (Number(settings().zoom) || 1));
      if (idx <= active) {
        view.scroll.scroll_to_item(active);
        sizeCx.notify();
      }
      view.measure(sizeCx);
    })
    .child(tabEl)
    .when(tabInfo.active && !isCompact, (el) => el.child(foot("left").left(0)))
    .when(tabInfo.active && !isCompact, (el) => el.child(foot("right").right(0)));
}

export function renderMoreButton(side, hiddenIds, stop, t) {
  return div()
    .h(TAB_HEIGHT)
    .self_end()
    .flex_none()
    .flex()
    .items_center()
    .when(side === "left", (el) => el.mr(4))
    .when(side === "right", (el) => el.ml(4).mr(6))
    .child(
      h_flex()
        .id(`more-${side}`)
        .h(22)
        .px(7)
        .items_center()
        .rounded(11)
        .text_size(11.5)
        .font_medium()
        .bg(t.raised)
        .text_color(t.muted)
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .accessibility_label(`${hiddenIds.length} more tabs`)
        .tooltip(`${hiddenIds.length} more`)
        .on_mouse_down("left", stop)
        .on_click(() =>
          openOverlay({
            mod: "ork-tabs",
            kind: "popup",
            width: 220,
            height: Math.min(310, hiddenIds.length * 31 + 10),
            props: { hidden: hiddenIds },
          }),
        )
        .child(side === "left" ? `‹ ${hiddenIds.length}` : `${hiddenIds.length} ›`),
    );
}

export function renderScrollFade(side, t) {
  const rect = PathBuilder.fill()
    .move_to("0%", "0%")
    .line_to("100%", "0%")
    .line_to("100%", "100%")
    .line_to("0%", "100%")
    .close()
    .build();
  const winObj = globalThis.window;
  return div()
    .absolute()
    .top(0)
    .h_full()
    .w(36)
    .when(side === "left", (el) => el.left(0))
    .when(side === "right", (el) => el.right(0))
    .when(Boolean(winObj?.paint_path), (el) =>
      el.child(
        winObj
          .paint_path(
            rect,
            Background.linear_gradient(side === "left" ? 270 : 90, `${t.chrome}00`, t.chrome),
          )
          .absolute()
          .top(0)
          .left(0)
          .size_full(),
      ),
    );
}
