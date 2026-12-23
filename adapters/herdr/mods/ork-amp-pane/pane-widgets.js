// Pane context, usage readout bay, effort badge, and action controls for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { run, settings, shared } from "herdr";

import { toggleWindowShade } from "./sampler.js";
import { ampMonoFont } from "./shared/amp-palette.js";
import { isAgentPane, paneContext, resolvePaneStatus } from "./shared/pane-model.js";
import { vfdCutout, vfdDotDivider, vfdFuelMatrix } from "./vfd.js";

export { renderPlainShellHeader, renderProgramIcon } from "./pane-shell.js";
export { isAgentPane, paneContext, resolvePaneStatus };

export function botIconPath(liveStatus) {
  if (liveStatus === "blocked") return "mods/ork-amp/bot-alert.svg";
  if (liveStatus === "working") return "mods/ork-amp/bot-working.svg";
  return "mods/ork-amp/bot-idle.svg";
}

export function ledDot(color, pulsing = false) {
  let dot = div().size(5).flex_none().rounded_full().bg(color);
  if (pulsing) {
    dot = dot.loop("opacity", { from: 0.32, to: 1, period: 900, easing: "ease-in-out" });
  }
  return dot;
}

export function faceplateGrooves(paneId, focused, p) {
  const hi = focused ? p.grooveHiFocus : p.grooveHiIdle;
  const lo = focused ? p.grooveLoFocus : p.grooveLoIdle;
  return v_flex().id(`amp-grooves-${paneId}`).flex_1().min_w(18).h(18).mx(12).gap(2.5)
    .justify_center().tooltip("Double-click to toggle WindowShade")
    .on_mouse_down("left", (ev, cx) => {
      if (ev.click_count === 2) {
        cx.stop_propagation();
        toggleWindowShade(cx);
      }
    }).child(div().w_full().h(1).bg(hi)).child(div().w_full().h(1).bg(lo));
}

export function renderShadeButton(paneId, shaded, t, p, inLcd = false) {
  const label = shaded ? "Expand full deck" : "WindowShade (compact bar)";
  const ink = inLcd ? p.lcdUnitFocus : t.dim;
  return div().id(`ph-shade-${paneId}`).size(18).flex_none().flex().items_center()
    .justify_center().rounded(2).cursor_pointer().tooltip(label).accessibility_label(label)
    .text_color(ink).hover((s) =>
      s.bg(inLcd ? p.lcdSlotHover : t.hover).text_color(inLcd ? p.lcdInkFocus : t.foreground),
    ).on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
      cx.stop_propagation();
      toggleWindowShade(cx);
    }).child(
      v_flex().items_center().justify_center().gap(2).child(div().w(8).h(1.5).bg(ink))
        .when(shaded, (el) => el.child(div().w(8).h(1.5).bg(p.lcdPhosphor))),
    );
}

function renderActionButton(t, id, iconName, label, command, args) {
  return div().id(id).p(3).rounded(2).text_color(t.dim).tooltip(label)
    .hover((s) => s.bg(t.hover).text_color(t.foreground))
    .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
      cx.stop_propagation();
      run(command, args);
    }).child(svg(`mods/pane/${iconName}.svg`).size(12));
}

export function renderUsageBay(
  paneId,
  reading,
  focused,
  monoFont,
  p,
  t,
  { standalone = true, expanded = false } = {},
) {
  const label = reading?.label || "Unavailable";
  const windows = !reading?.stale && Array.isArray(reading?.windows) ? reading.windows : [];
  const chips =
    windows.length > 0
      ? windows.slice(0, 2).map((win) => ({
          val: `${win.pct}%`,
          unit: win.unit || win.period || "",
          pct: win.pct,
          warn: Boolean(reading?.warning) || win.pct <= 20,
          mid: win.pct > 20 && win.pct <= 45,
        }))
      : null;
  const openUsage = (_e, cx) => {
    cx.stop_propagation();
    run("layout.select", { stack: "panel-body", child: "ork" });
    run("layout.show", { id: "panel" });
    run("ork-amp.usage");
  };

  const expandedChannels = standalone && expanded && Boolean(chips && chips.length > 0);
  const inner = Button.new("ph-usage-" + paneId).tab_stop(true).flex_none().flex()
    .when(expandedChannels, (el) =>
      el.flex_col().items_stretch().justify_center().w(144).px(9).gap(8),
    ).when(!expandedChannels, (el) => el.items_center().justify_center().gap(7))
    .when(standalone && !expandedChannels, (el) => el.size_full().px(8))
    .when(standalone && expandedChannels, (el) => el.h_full())
    .when(!standalone, (el) => el.h(18).pl(7).pr(3).border_l_1().border_color(p.lcdDivider))
    .when(Boolean(reading?.warning), (el) => el.bg(`${t.blocked}18`)).cursor_pointer()
    .accessibility_label("Open Usage" + (reading ? " · " + label + " · " + reading.hint : ""))
    .tooltip([reading?.hint, "Open Usage"].filter(Boolean).join("\n"))
    .focus((style) => style.border_1().border_color(p.lcdPeak))
    .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click(openUsage);

  const populated = chips
    ? inner.children(
        chips.map((chip, idx) => {
          const valColor = chip.warn
            ? t.blocked
            : chip.mid
              ? p.lcdPeak
              : focused
                ? p.lcdInkFocus
                : p.lcdUnitFocus;
          const dotColor = chip.warn
            ? t.blocked
            : chip.mid
              ? p.lcdPeak
              : focused
                ? p.lcdPhosphor
                : p.lcdPhosphorDim;
          const unitColor = focused ? p.lcdUnitFocus : p.lcdUnitIdle;
          let valEl = div().flex_none().text_size(11).font_bold().text_color(valColor)
            .child(chip.val);
          let unitEl = chip.unit
            ? div().flex_none().text_size(9.5).font_medium().text_color(unitColor)
                .child(chip.unit.toUpperCase())
            : null;
          if (monoFont) {
            valEl = valEl.font_family(monoFont);
            if (unitEl) unitEl = unitEl.font_family(monoFont);
          }
          if (expandedChannels) {
            const segments = 10;
            const litSegments =
              chip.pct == null
                ? 0
                : chip.pct <= 0
                  ? 0
                  : Math.max(1, Math.round((Math.min(100, chip.pct) / 100) * segments));
            return v_flex().w_full().gap(3.5).child(
                h_flex().w_full().items_center().justify_between().gap(8).child(valEl)
                  .when(Boolean(unitEl), (row) => row.child(unitEl)),
              ).child(
                h_flex().w_full().items_center().gap(1.5).children(
                    Array.from({ length: segments }, (_, segIdx) =>
                      div().flex_1().h(4).rounded(0.5)
                        .bg(segIdx < litSegments ? dotColor : p.vfdSegmentOff)
                        .opacity(segIdx < litSegments ? (focused ? 0.94 : 0.72) : 0.5),
                    ),
                  ),
              );
          }
          return h_flex().flex_none().items_center().gap(5).when(idx > 0, (el) =>
              el.child(div().pr(2).child(vfdDotDivider(p.lcdPhosphorDim, focused))),
            ).child(
              h_flex().flex_none().items_center().gap(4.5).when(chip.pct != null, (row) =>
                  row.child(vfdFuelMatrix(chip.pct, dotColor, p.lcdOff, focused)),
                ).child(valEl).when(Boolean(unitEl), (row) => row.child(unitEl)),
            );
        }),
      )
    : (() => {
        let fallbackEl = div().max_w(148).truncate().text_size(9.5).font_semibold()
          .text_color(reading?.warning ? t.blocked : p.lcdUnitIdle).child(label.toUpperCase());
        if (monoFont) fallbackEl = fallbackEl.font_family(monoFont);
        return inner.child(fallbackEl);
      })();

  if (!standalone) return populated;
  return vfdCutout(focused, p, (bay) => bay.items_center().child(populated), {
    h: expanded ? null : 25,
    warn: Boolean(reading?.warning),
  });
}

export function renderEffortBadge(level, label, p, monoFont, t) {
  if (!level) {
    let fallback = div().text_size(11).font_semibold().text_color(t.muted)
      .child(label.toUpperCase());
    if (monoFont) fallback = fallback.font_family(monoFont);
    return fallback;
  }
  const ink = p.effortTiers?.[level - 1] || t.muted;
  const bars = h_flex().items_end().gap(1.5).h(10).children(
      [4, 6, 8, 10].map((height, index) =>
        div().w(1.5).h(height).rounded(0.5).bg(index < level ? ink : `${ink}30`),
      ),
    );
  let textEl = div().text_size(11).font_semibold().text_color(ink).child(label.toUpperCase());
  if (monoFont) textEl = textEl.font_family(monoFont);
  return h_flex().flex_none().items_center().h(18).gap(4).tooltip(`Effort: ${label}`)
    .child(bars).child(textEl);
}

export function appendZoomPill(container, paneId, paneInfo, allPanes, t) {
  const monoFont = ampMonoFont(settings(), shared);
  return container.child(
    h_flex().id(`ph-zoomed-${paneId}`).flex_none().h(18).px(5).gap(4).items_center().rounded(2)
      .border_1().border_color(`${t.accent}48`).bg(`${t.accent}14`).font_family(monoFont)
      .text_size(10).font_semibold().text_color(t.accent).cursor_pointer()
      .hover((s) => s.bg(`${t.accent}28`)).tooltip("Show all panes")
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
        cx.stop_propagation();
        run("pane.zoom", { pane: paneId });
      }).child(svg("mods/pane/unzoom.svg").size(10.5))
      .child(`ZOOMED · ${allPanes.filter((o) => o.tab === paneInfo.tab).length}`),
  );
}

export function appendHoverControls(container, paneId, paneInfo, t) {
  return container.child(
    h_flex().flex_none().items_center().gap(1).child(
        renderActionButton(t, `ph-r-${paneId}`, "split-right", "Split right", "pane.split", {
          direction: "right",
          pane: paneId,
        }),
      ).child(
        renderActionButton(t, `ph-d-${paneId}`, "split-down", "Split down", "pane.split", {
          direction: "down",
          pane: paneId,
        }),
      ).child(
        renderActionButton(
          t,
          `ph-z-${paneId}`,
          paneInfo.zoomed ? "unzoom" : "zoom",
          paneInfo.zoomed ? "Unzoom pane" : "Zoom pane",
          "pane.zoom",
          { pane: paneId },
        ),
      ).child(
        renderActionButton(t, `ph-x-${paneId}`, "close", "Close pane", "pane.close", {
          pane: paneId,
        }),
      ),
  );
}
