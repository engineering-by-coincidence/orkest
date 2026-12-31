// Subtle Winamp-inspired Mini-LCD Deck (`ork-amp-deck`) for Herdr Desktop (`layouts/ork-amp.json`).
// Pure GPU-native animations (.loop) — zero JS timers.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, View } from "gpui-kit";
import { agents, layout, panes, run, shared, spaces, terminals, theme } from "herdr";

import { ampBrushedBg } from "./shared/amp-ui.js";
import { findNode } from "./shared/sidebar.js";
import { countBlockedWorkers } from "./shared/worker.js";

const EQ_BARS = [
  { min: 4, max: 14, period: 490, color: "#28d964" },
  { min: 5, max: 19, period: 640, color: "#39e86d" },
  { min: 7, max: 23, period: 530, color: "#6ef065" },
  { min: 6, max: 21, period: 760, color: "#b6eb4c" },
  { min: 7, max: 24, period: 590, color: "#f0b938" },
  { min: 5, max: 18, period: 710, color: "#39e86d" },
  { min: 3, max: 13, period: 460, color: "#28d964" },
];

function grooves() {
  return v_flex().flex_1().min_w(6).gap(2).justify_center()
    .child(div().w_full().h(1).bg("#3a4457")).child(div().w_full().h(1).bg("#11151d"))
    .child(div().w_full().h(1).bg("#313a4b"));
}

function ledPip(color, pulsing = false) {
  let core = div().size(5).rounded_full().bg(color);
  if (pulsing) {
    core = core.loop("opacity", { from: 0.35, to: 1, period: 900, easing: "ease-in-out" });
  }
  return div().size(7).flex_none().rounded_full().bg("#07090c").border_1()
    .border_color("#3d4759").flex().items_center().justify_center().child(core);
}

function lcdChip(val, unit, warn, t) {
  return h_flex().flex_none().items_center().gap(3).child(
      div().px(4).py(0.5).rounded(1).bg("#05080a").border_1()
        .border_color(warn ? "#5e2530" : "#1c3329").text_size(9).font_semibold()
        .text_color(warn ? t.blocked : "#5cf08c").child(val),
    ).child(div().text_size(8).font_medium().text_color("#5b7a69").child(unit));
}

export default class AmpDeck extends View {
  render() {
    const t = theme();
    const root = layout();
    const sidebar = findNode(root, "sidebar");
    const width = sidebar?.size?.px ?? 270;
    const isNarrow = width < 160;

    const list = agents();
    let working = 0;
    let blocked = countBlockedWorkers(terminals(), list);
    let done = 0;
    let idle = 0;
    for (const agent of list) {
      if (agent.status === "working") working += 1;
      else if (agent.status === "blocked") blocked += 1;
      else if (agent.status === "done") done += 1;
      else idle += 1;
    }

    const mode = blocked > 0 ? "blocked" : working > 0 ? "working" : done > 0 ? "done" : "idle";
    const ledColor =
      mode === "blocked"
        ? t.blocked
        : mode === "working"
          ? t.working
          : mode === "done"
            ? t.done
            : "#354052";
    const allSpaces = spaces();
    const activeSpace = allSpaces.find((s) => s.active);
    const spaceName = activeSpace?.name || "herdr";
    const focusedPane = panes().find((p) => p.focused) ?? null;
    const telemetry = shared("ork.telemetry") || {};
    const reading = focusedPane?.terminal ? telemetry?.byTerminal?.[focusedPane.terminal] : null;
    const windows = Array.isArray(reading?.windows) ? reading.windows.slice(0, 2) : [];
    const chips =
      windows.length > 0
        ? windows.map((win) => ({
            unit: String(win.unit || win.period || "")
              .trim()
              .split(/\s+/u)[0]
              .toUpperCase(),
            val: `${win.pct}%`,
            warn: Boolean(reading?.warning) || win.pct <= 20,
          }))
        : [
            { unit: "AGT", val: String(list.length), warn: false },
            { unit: "SPC", val: String(allSpaces.length), warn: false },
          ];

    const eqBars = (bars, height) =>
      h_flex().items_end().gap(2).h(height).flex_none().children(
          bars.map((bar, idx) => {
            const maxH = Math.min(height, bar.max);
            const minH = Math.min(maxH - 1, bar.min);
            if (mode === "working") {
              return div().id(`amp-eq-${idx}`).w(3).h(maxH).rounded(0.5).bg(bar.color)
                .loop("height", {
                  from: minH,
                  to: maxH,
                  period: bar.period,
                  easing: "ease-in-out",
                });
            }
            if (mode === "blocked") {
              return div().id(`amp-eq-blk-${idx}`).w(3)
                .h(idx % 2 === 0 ? Math.min(height, 15) : Math.min(height, 9)).rounded(0.5)
                .bg(idx % 2 === 0 ? t.blocked : t.accent)
                .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
            }
            if (mode === "done") {
              return div().w(3).h(5).rounded(0.5).bg("#34c769");
            }
            return div().w(3).h(2).rounded(0.5).bg("#1a3b2a");
          }),
        );

    const onActivate = () => {
      if (list.length > 0) run("agent.next");
      else run("app.palette");
    };

    if (isNarrow) {
      return h_flex().id("amp-deck-rail").size_full().items_center().justify_center().px(6)
        .py(4).cursor_pointer()
        .tooltip(`Herdr Amp · ${working} working, ${blocked} blocked, ${idle} idle`)
        .on_click(onActivate).child(
          div().w_full().h(30).rounded(2).bg("#080b0e").border_1().border_color("#353f52")
            .flex().items_center().justify_center().child(eqBars(EQ_BARS.slice(0, 4), 16)),
        );
    }

    const parts = [];
    if (blocked > 0) parts.push(`${blocked} BLK`);
    if (working > 0) parts.push(`${working} RUN`);
    if (done > 0) parts.push(`${done} RDY`);
    if (parts.length === 0) parts.push(`${idle} IDL`);
    const readout = parts.join(" · ");

    const badgeText =
      mode === "blocked" ? "ATTN" : mode === "working" ? "LIVE" : mode === "done" ? "DONE" : "STBY";
    const badgeColor =
      mode === "blocked"
        ? t.blocked
        : mode === "working"
          ? "#39e86d"
          : mode === "done"
            ? t.done
            : "#546b60";
    const readoutColor =
      mode === "blocked" ? "#ff8b96" : mode === "working" ? "#68f294" : "#5e9172";

    return div().id("amp-deck").size_full().px(8).py(5).child(
        // Outer raised bevel shadow (bottom + right)
        div().size_full().rounded(2).border_r_1().border_b_1().border_color("#0b0e13")
          .cursor_pointer().tooltip(
            `${spaceName} · ${working} working, ${blocked} blocked, ${done} done, ${idle} idle · Click for next agent`,
          ).on_click(onActivate).child(
            // Inner raised bevel highlight (top + left) + brushed metal face
            v_flex().relative().size_full().rounded(2).border_t_1().border_l_1()
              .border_color("#3e485c").px(6).py(4).gap(4)
              .child(ampBrushedBg("#28303f", "#1a1f29"))
              // Winamp grooved micro-header
              .child(
                h_flex().w_full().h(12).items_center().gap(5).child(grooves()).child(
                    div().flex_none().text_size(8.5).font_semibold().text_color("#a9b8ce")
                      .child("HERDR AMP"),
                  ).child(grooves())
                  .child(ledPip(ledColor, mode === "working" || mode === "blocked")),
              )
              // Recessed dark LCD readout well (EQ on left, 2-line status + kbps-style fuel chips on right)
              .child(
                div().w_full().flex_1().min_h(0).rounded(1.5).border_r_1().border_b_1()
                  .border_color("#3a4457").child(
                    h_flex().size_full().rounded(1.5).border_t_1().border_l_1()
                      .border_color("#05070a").bg("#080b0e").px(7).py(4).items_center()
                      .justify_between().gap(8).child(eqBars(EQ_BARS, 24)).child(
                        v_flex().flex_1().min_w(0).h_full().justify_between().items_end().child(
                            h_flex().w_full().items_center().justify_end().gap(5).child(
                                div().min_w(0).truncate().text_size(10.5).font_semibold()
                                  .text_color(readoutColor).child(readout),
                              ).child(
                                div().flex_none().px(4).py(0.5).rounded(1).bg("#10171b")
                                  .border_1().border_color("#1e2d2b").text_size(8)
                                  .font_semibold().text_color(badgeColor).child(badgeText),
                              ),
                          ).child(
                            h_flex().items_center().justify_end().gap(6)
                              .children(chips.map((c) => lcdChip(c.val, c.unit, c.warn, t))),
                          ),
                      ),
                  ),
              ),
          ),
      );
  }
}
