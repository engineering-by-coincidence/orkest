// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Element-tree helpers for `ork-amp-tabs`: overflow menu, Winamp tab slots, fade, and panel switches.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { Background, div, image, svg } from "gpui-kit";
import { closeOverlay, openOverlay, props, run, settings, spaces } from "herdr";

import { AMP_FULL_RECT, ampLedPip, ampMiniStreamEq, ampPaintPath } from "./shared/amp-ui.js";
import { tabLabel, tabLabelMaxWidth } from "./shared/sidebar.js";
import { confirmedPanes } from "./shared/restored.js";
import { attentionGlow } from "./shared/attention.js";

export const TAB_HEIGHT = 35;

export function winampGripStrip(p) {
  return v_flex().flex_1().min_w(20).h(TAB_HEIGHT).self_end().justify_center().px(18).gap(3)
    .child(div().w_full().h(1).bg(p.grooveHiIdle))
    .child(div().w_full().h(1).bg(p.grooveLoIdle));
}

export function renderTabIconButton(
  id,
  iconEl,
  btnLabel,
  action,
  t,
  p,
  stop,
  isRound = false,
  size = isRound ? 22 : 26,
) {
  return div().id(id).size(size).flex_none().flex().items_center().justify_center()
    .rounded(isRound ? size / 2 : 3).border_1().border_color(isRound ? t.border : "#00000000")
    .when(isRound, (el) => el.bg(p.switchBg)).text_color(t.dim)
    .hover((s) => s.bg(t.hover).text_color(t.foreground).border_color(p.switchBorder))
    .accessibility_label(btnLabel).tooltip(btnLabel).on_mouse_down("left", stop)
    .on_click(action).child(iconEl);
}

export function renderRightControls(view, ctx) {
  const {
    body,
    enabled,
    hasPanelIcons,
    hasPanelLabels,
    isCompact,
    isWindows,
    monoFont,
    orkSummary,
    p,
    panel,
    space,
    stop,
    t,
    win,
  } = ctx;

  const panelButton = (id, btnLabel, iconPath, alertColor = null) => {
    const hint = id === "ork" ? orkSummary.hint : btnLabel;
    const isOn = Boolean(panel && !panel.hidden && body?.active === id);
    return h_flex().id(`panel-${id}`).h(26).px(12).gap(6).flex_none().items_center()
      .rounded(2.5).border_1().border_color(isOn ? p.rowActiveBorder : p.switchBorder)
      .bg(isOn ? p.switchOnBg : p.switchBg).accessibility_label(hint)
      .when(!hasPanelLabels || hint !== btnLabel, (el) => el.tooltip(hint)).font_family(monoFont).text_size(10)
      .font_semibold().text_color(isOn ? t.foreground : t.muted)
      .hover((s) => s.bg(t.hover).text_color(t.foreground).border_color(p.rowHoverBorder))
      .on_mouse_down("left", stop)
      .on_click((_e, clickCx) => view.choosePanel(space, isOn ? null : id, clickCx))
      .when(id === "ork" && orkSummary.hasBlocked, (el) => el.relative().child(attentionGlow(t.blocked, 3)))
      .when(Boolean(alertColor), (el) => el.child(ampLedPip(alertColor, true)))
      .when(isOn, (el) =>
        el.relative().child(div().absolute().bottom(0).left(0).right(0).h(2).bg(t.accent)),
      ).child(
        svg(iconPath).size(12.5).when(id === "ork" && isOn, (el) => el.text_color(t.accent)),
      ).when(hasPanelLabels, (el) => el.child(btnLabel.toUpperCase()));
  };

  const orkAlert = orkSummary.hasBlocked ? t.blocked : orkSummary.waiting ? t.accent : null;

  const windowIcon = (name) =>
    svg(`mods/tabs/win-${name}.svg`).size(isWindows && !isCompact ? 16 : 14);
  let captionSize = 22;
  if (isCompact) captionSize = 20;
  else if (isWindows) captionSize = 28;

  return h_flex().h(TAB_HEIGHT).self_end().flex_none().items_center().gap(4)
    .when(hasPanelIcons && enabled.includes("ork"), (el) =>
      el.child(panelButton("ork", "Orkest", "mods/ork-amp/ork.svg", orkAlert)),
    ).when(hasPanelIcons && enabled.includes("files"), (el) =>
      el.child(panelButton("files", "Files", "mods/files/file.svg")),
    ).when(hasPanelIcons && enabled.includes("changes"), (el) =>
      el.child(panelButton("changes", "Changes", "mods/changes/changes.svg")),
    ).when(Boolean(win?.buttons), (el) =>
      el.child(
        h_flex().ml(isCompact ? 0 : 12).gap(isCompact ? 4 : 6).flex_none().child(
            renderTabIconButton(
              "minimize",
              windowIcon("min"),
              "Minimize",
              () => run("window.minimize"),
              t,
              p,
              stop,
              !isWindows,
              captionSize,
            ),
          ).child(
            renderTabIconButton(
              "maximize",
              windowIcon(win.maximized ? "restore" : "max"),
              win.maximized ? "Restore" : "Maximize",
              () => run("window.maximize"),
              t,
              p,
              stop,
              !isWindows,
              captionSize,
            ),
          ).child(
            renderTabIconButton(
              "close-window",
              windowIcon("close"),
              "Close window",
              () => run("window.close"),
              t,
              p,
              stop,
              !isWindows,
              captionSize,
            ),
          ),
      ),
    );
}

export function renderHiddenTabsMenu(view, t, monoFont) {
  const close = () => closeOverlay(props().overlay);
  const allPanes = confirmedPanes();
  const tabs = (spaces().find((s) => s.active)?.tabs ?? []).filter((tab) =>
    view.menu.ids.includes(tab.id),
  );
  const pick = (tab) => {
    close();
    run("tab.select", { id: tab.id });
  };
  return v_flex().id("hidden-tabs").track_focus(view.menu.focus).w_full().min_h(0).p(5)
    .bg(t.popover).font_family(monoFont).text_size(11.5).when(tabs.length > 9, (el) =>
      el.h(300).overflow_y_scrollbar().mode("hover").track_scroll(view.menu.scroll),
    ).on_key_down((event, keyCx) => {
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
    }).children(
      tabs.map((tab, idx) => {
        const lead =
          allPanes.find((p) => p.tab === tab.id && p.program?.agent) ??
          allPanes.find((p) => p.tab === tab.id);
        const program = lead?.program;
        return h_flex().id(`hidden-tab-${tab.id}`).h(31).px(8).gap(9).rounded(2).items_center()
          .flex_none().text_color(t.foreground)
          .when(idx === view.menu.at, (el) => el.bg(t.selected)).hover((s) => s.bg(t.hover))
          .cursor_pointer().on_click(() => pick(tab)).child(
            div().size(14).flex_none().when(Boolean(program?.icon), (el) =>
                el.child(
                  program.tint
                    ? svg(program.icon).size(14).text_color(t.muted)
                    : image(program.icon).size(14),
                ),
              ),
          ).child(div().flex_1().min_w(0).truncate().child(tabLabel(tab, lead)))
          .when(tab.status === "working", (el) => el.child(ampLedPip(t.working, true)))
          .when(tab.status === "blocked" || tab.status === "done", (el) =>
            el.child(ampLedPip(t[tab.status], tab.status === "blocked")),
          );
      }),
    );
}

export function renderTabSlot(view, tabInfo, idx, ctx) {
  const {
    active,
    activeTabBg,
    activeTabInk,
    allPanes,
    closeInk,
    isCompact,
    isNarrowTab,
    monoFont,
    p,
    sheetColor,
    shown,
    space,
    stop,
    streamingMap,
    t,
    tabWidth,
  } = ctx;
  const tabPanes = allPanes.filter((pItem) => pItem.tab === tabInfo.id);
  const lead = tabPanes.find((pItem) => pItem.program?.agent) ?? tabPanes[0];
  const isTabStreaming = tabPanes.some((pItem) => Boolean(streamingMap[pItem.pane]));
  const program = lead?.program;
  const name = tabLabel(tabInfo, lead);
  const hasProgramSheet = Boolean(tabInfo.active && sheetColor);
  const ink = tabInfo.active ? activeTabInk : t.muted;
  const shouldSqueeze = Boolean(tabInfo.active && isNarrowTab);
  const labelMaxW = tabLabelMaxWidth(
    tabWidth,
    shown.length,
    tabInfo.active,
    isCompact,
    shouldSqueeze,
  );

  const tabEl = h_flex().id(`tab-${tabInfo.id}`).relative().h(TAB_HEIGHT - 2)
    .px(shouldSqueeze ? 5 : 12).gap(shouldSqueeze ? 4 : 7).rounded_t(3).items_center()
    .flex_none().font_family(monoFont).text_size(11.5).tooltip(name).border_t_1().border_l_1()
    .border_r_1().border_color(tabInfo.active ? t.border : p.switchBorder)
    .when(tabInfo.active, (el) =>
      el.bg(activeTabBg).font_medium().when(Number.isFinite(tabWidth), (inner) =>
          inner.max_w(Math.max(0, tabWidth - (isCompact ? 0 : 12))),
        ).child(div().absolute().top(0).left(0).right(0).h(2).bg(p.lcdPeak)),
    ).when(!tabInfo.active, (el) => el.bg(p.switchBg).hover((s) => s.bg(t.hover)))
    .when(!hasProgramSheet && tabInfo.active, (el) => el.hover((s) => s.bg(activeTabBg)))
    .text_color(ink).on_mouse_down("left", (event, downCx) => {
      downCx.stop_propagation();
      view.pressed = tabInfo.id;
      if (event.click_count === 2) run("tab.rename", { id: tabInfo.id });
    }).on_mouse_up("left", () => {
      const from = view.pressed;
      view.pressed = null;
      if (from && from !== tabInfo.id && shown.some((item) => item.id === from)) {
        run("tab.move", { id: from, index: idx + 1 });
      } else {
        run("tab.select", { id: tabInfo.id });
      }
    }).on_mouse_down("right", (_e, rightCx) => {
      rightCx.stop_propagation();
      openOverlay({
        mod: "menu",
        kind: "popup",
        width: 200,
        props: { tab: "tab", target: { id: tabInfo.id, space: space.id } },
      });
    }).when(Boolean(program?.icon), (el) =>
      el.child(
        div().flex_none().opacity(tabInfo.active ? 1 : 0.65).child(
            program.tint
              ? svg(program.icon).size(13).text_color(ink)
              : image(program.icon).size(13),
          ),
      ),
    ).child(div().min_w(0).max_w(labelMaxW).truncate().child(name))
    .when(!shouldSqueeze && Boolean(tabInfo.zoomed), (el) =>
      el.child(svg("mods/pane/unzoom.svg").size(12).flex_none().text_color(t.accent)),
    ).when(!shouldSqueeze && tabInfo.status === "working", (el) =>
      el.child(
        isTabStreaming
          ? ampMiniStreamEq(`tab-${tabInfo.id}`, [p.lcdPhosphorDim, p.lcdPhosphor, p.lcdPeak])
          : ampLedPip(tabInfo.active ? p.lcdPhosphor : t.working, true),
      ),
    )
    .when(!shouldSqueeze && (tabInfo.status === "blocked" || tabInfo.status === "done"), (el) =>
      el.child(ampLedPip(t[tabInfo.status], tabInfo.status === "blocked")),
    ).when(tabInfo.active && !shouldSqueeze, (el) =>
      el.child(
        div().id(`close-${tabInfo.id}`).flex_none().text_color(closeInk ?? t.dim)
          .hover((s) => s.text_color(ink)).accessibility_label("Close tab").tooltip("Close tab")
          .on_mouse_down("left", stop).on_click((_e, closeCx) => {
            closeCx.stop_propagation();
            run("tab.close", { id: tabInfo.id });
          }).child(svg("mods/pane/close.svg").size(11)),
      ),
    );

  return h_flex().id(`tab-slot-${tabInfo.id}`).relative().h(TAB_HEIGHT).items_end().flex_none()
    .mr(3).on_size_change((size, sizeCx) => {
      view.widths.set(tabInfo.id, size.width / (Number(settings().zoom) || 1));
      if (idx <= active) {
        view.scroll.scroll_to_item(active);
        sizeCx.notify();
      }
      view.measure(sizeCx);
    }).child(tabEl);
}

export function renderMoreButton(side, hiddenIds, stop, t, monoFont) {
  return div().h(TAB_HEIGHT).self_end().flex_none().flex().items_center()
    .when(side === "left", (el) => el.mr(4)).when(side === "right", (el) => el.ml(4).mr(6))
    .child(
      h_flex().id(`more-${side}`).h(22).px(7).items_center().rounded(2).border_1()
        .border_color(t.border).font_family(monoFont).text_size(10.5).font_medium().bg(t.raised)
        .text_color(t.muted).hover((s) => s.bg(t.hover).text_color(t.foreground))
        .accessibility_label(`${hiddenIds.length} more tabs`)
        .tooltip(`${hiddenIds.length} more`).on_mouse_down("left", stop).on_click(() =>
          openOverlay({
            mod: "ork-amp-tabs",
            kind: "popup",
            width: 220,
            height: Math.min(310, hiddenIds.length * 31 + 10),
            props: { hidden: hiddenIds },
          }),
        ).child(side === "left" ? `‹ ${hiddenIds.length}` : `${hiddenIds.length} ›`),
    );
}

export function renderScrollFade(side, t) {
  return div().absolute().top(0).h_full().w(32).when(side === "left", (el) => el.left(0))
    .when(side === "right", (el) => el.right(0)).child(
      ampPaintPath(
        AMP_FULL_RECT,
        Background.linear_gradient(side === "left" ? 270 : 90, `${t.chrome}00`, t.chrome),
      ).absolute().top(0).left(0).size_full(),
    );
}
