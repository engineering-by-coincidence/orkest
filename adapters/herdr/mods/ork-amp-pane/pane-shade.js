// WindowShade (30px) compact single-band Winamp pane header for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex } from "gpui-base";
import { Background, div } from "gpui-kit";
import { run, settings } from "herdr";

import { ledDot, renderShadeButton, renderUsageBay } from "./pane-widgets.js";
import { AMP_FULL_RECT, ampPaintPath } from "./shared/amp-ui.js";
import { lcdClock, lcdTransport } from "./vfd.js";
import { lcdVisualizer } from "./vis-meters.js";

export function renderShadedPaneDeck(view, ctx) {
  const {
    agentFaceSeed,
    clockDisplay,
    displayName,
    displayTaskText,
    etched,
    isShowUsage,
    lcdInk,
    monoFont,
    p,
    paneId,
    paneInfo,
    reading,
    showClock,
    st,
    state,
    stateColor,
    t,
    toggleStatusBay,
    visMode,
    width,
  } = ctx;

  return h_flex().id(`pane-head-${paneId}`).relative().size_full().font_family(monoFont)
    .px(width < 420 ? 6 : 8).py(3).items_center().border_t_2()
    .border_color(paneInfo.focused ? t.accent : p.switchBorder).child(
      ampPaintPath(
        AMP_FULL_RECT,
        Background.linear_gradient(
          180,
          paneInfo.focused ? p.faceFocusTop : p.faceIdleTop,
          paneInfo.focused ? p.faceFocusBot : p.faceIdleBot,
        ),
      ).absolute().top(0).left(0).size_full(),
    ).on_size_change(({ width: nextW, height }, sizeCx) => {
      const z = Number(settings().zoom) || 1;
      const logicalH = height / z;
      if (Math.abs(nextW - view.barWidth) < 4 && Math.abs(logicalH - view.barHeight) < 4) return;
      view.barWidth = nextW;
      view.barHeight = logicalH;
      sizeCx.notify();
    }).on_hover((isHovered, hoverCx) => {
      view.isHovered = isHovered;
      hoverCx.notify();
    }).on_click(() => run("pane.focus", { pane: paneId })).child(
      div().w_full().h(24).rounded(2).border_r_1().border_b_1()
        .border_color(paneInfo.focused ? p.lcdInsetLight : p.switchBorder).child(
          h_flex().size_full().rounded(2).border_t_1().border_l_1().border_color(p.lcdInsetDark)
            .bg(p.lcdBg).px(7).items_center().gap(7).child(
              lcdVisualizer(
                paneId,
                visMode,
                st,
                paneInfo.focused,
                view.levels,
                view.peaks,
                view.history,
                view.tick,
                p,
                t,
                (c) => view.cycleVisualizer(c, paneId),
                view.visMorphFrame,
                view.visMorphSeed,
                false,
                agentFaceSeed,
              ),
            ).child(lcdTransport(paneId, st, paneInfo.focused, p, t)).when(showClock, (el) =>
              el.child(
                lcdClock(
                  clockDisplay,
                  st,
                  paneInfo.focused,
                  p,
                  t,
                  view.flashLabel,
                  view.flashFrame,
                  view.flashSeed,
                ),
              ),
            ).child(div().w(1).h(12).flex_none().bg(p.lcdDivider)).child(
              etched(
                div().flex_none().text_size(11).font_bold()
                  .text_color(paneInfo.focused ? p.lcdPeak : p.lcdUnitFocus).max_w(110)
                  .truncate().child(displayName.toUpperCase()),
              ),
            ).child(
              h_flex().id(`amp-ticker-shade-${paneId}`).min_w(0).flex_1().h(18).px(3)
                .items_center().rounded(1.5).overflow_hidden().cursor_pointer()
                .tooltip("Click to expand VFD status").hover((s) => s.bg(p.lcdSlotHover))
                .on_mouse_down("left", (_e, clickCx) => clickCx.stop_propagation())
                .on_click(toggleStatusBay).on_hover((isHov, hovCx) => {
                  view.isTickerHovered = isHov;
                  if (!isHov) {
                    view.tickerOffset = 0;
                    view.tickerPhase = 0;
                  }
                  hovCx.notify();
                }).child(
                  etched(
                    div().min_w(0).flex_1().truncate().text_size(11)
                      .text_color(view.isTickerHovered ? p.lcdPhosphor : lcdInk)
                      .child(displayTaskText),
                  ),
                ),
            ).when(isShowUsage, (line) =>
              line.child(
                renderUsageBay(paneId, reading, paneInfo.focused, monoFont, p, t, {
                  standalone: false,
                }),
              ),
            ).child(
              ledDot(
                st === "idle" ? p.ledOff : st === "working" ? p.lcdUnitFocus : stateColor,
                st === "blocked",
              ),
            ).when(st === "blocked", (el) =>
              el.child(
                div().text_size(12).font_bold().text_color(t.blocked).accessibility_label(state)
                  .tooltip(state).child("!"),
              ),
            ).child(renderShadeButton(paneId, true, t, p, true)),
        ),
    );
}
