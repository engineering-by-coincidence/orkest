// Spectrum, oscilloscope, stereo VU, activity tape, off, and phosphor-dissolve visualizers for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { Background, div, PathBuilder } from "gpui-kit";
import { setShared, shared } from "herdr";

import { AMP_VIS_MODES_KEY } from "./shared/amp-palette.js";
import { ampPaintPath } from "./shared/amp-ui.js";
import {
  COMPACT_SPARK_COLS,
  dotHash,
  EQ_BANDS,
  EQ_MAX_H,
  EXPANDED_EQ_BANDS,
  EXPANDED_VIS_H,
  EXPANDED_VIS_W,
  EXPANDED_VU_SEGMENTS,
  SPARK_COLS,
  VIS_MODES,
  VIS_TITLES,
  VIS_W,
  VU_SEGMENTS,
} from "./vfd.js";
import { eqBarColor, renderFaceVis, sampleBand } from "./vis-face.js";

export function getVisMode(paneId) {
  const map = shared(AMP_VIS_MODES_KEY);
  const mode =
    paneId && map && typeof map === "object" && Object.hasOwn(map, paneId) ? map[paneId] : null;
  if (mode === "face") return "wave";
  if (typeof mode === "string" && VIS_MODES.includes(mode)) return mode;
  return "spectrum";
}

export function setPaneVisMode(paneId, mode) {
  if (!paneId) return;
  const raw = shared(AMP_VIS_MODES_KEY);
  const next = raw && typeof raw === "object" && !Array.isArray(raw) ? { ...raw } : {};
  next[paneId] = mode;
  setShared(AMP_VIS_MODES_KEY, next);
}

export function renderSpectrumVis(paneId, status, focused, levels, peaks, p, t, expanded = false) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const bands = expanded ? EXPANDED_EQ_BANDS : EQ_BANDS;
  const barW = expanded ? 6 : 3.5;
  const barGap = expanded ? 1.8 : 1.5;
  const minBar = expanded ? 3 : 2.5;
  const peakH = expanded ? 1.5 : 1;

  const barsRow = h_flex().w(visW).h(maxH).items_end().justify_center().gap(barGap).children(
      Array.from({ length: bands }, (_, idx) => {
        if (status === "blocked") {
          return div().id(`amp-pane-eq-blk-${paneId}-${idx}`).w(barW)
            .h(Math.round(maxH * (idx % 2 === 0 ? 0.85 : 0.52))).rounded(0.5)
            .bg(idx % 2 === 0 ? t.blocked : p.lcdPeak)
            .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
        }
        const level = sampleBand(levels, idx, bands);
        const peak = sampleBand(peaks, idx, bands);
        const barH = Math.max(minBar, Math.round(minBar + level * (maxH - minBar)));
        const peakY = Math.round(peak * (maxH - peakH - 1));
        const hasSignal = level > 0.04;
        const showPeak = peak > 0.14 && peakY >= barH;
        const color = hasSignal
          ? eqBarColor(barH, p, maxH)
          : status === "done"
            ? focused
              ? p.lcdDone
              : p.lcdPhosphorDim
            : p.lcdOff;
        const peakColor = peakY >= maxH * 0.8 ? p.lcdPeak : p.lcdInkFocus;
        return div().relative().w(barW).h(maxH).flex().items_end().child(
            div().id(`amp-pane-eq-${paneId}-${idx}`).w(barW).h(barH).rounded(0.5).bg(color)
              .opacity(focused ? 0.96 : 0.68)
              .transition("height", { duration: 135, easing: "ease-out" }),
          ).when(showPeak, (col) =>
            col.child(
              div().id(`amp-pane-pk-${paneId}-${idx}`).absolute().left(0)
                .bottom(Math.min(maxH - peakH, peakY)).w(barW).h(peakH).bg(peakColor)
                .opacity(focused ? 0.92 : 0.58),
            ),
          );
      }),
    );

  if (!expanded) return barsRow;
  const grooveOffsets = [5, 10, 15, 20, 25, 30, 35];
  return div().relative().w(visW).h(maxH).overflow_hidden().child(barsRow).children(
      grooveOffsets.map((y) =>
        div().absolute().left(0).right(0).bottom(y).h(1).bg(p.lcdBg).opacity(0.62),
      ),
    );
}

export function renderWaveVis(
  paneId,
  status,
  focused,
  levels,
  tick,
  p,
  t,
  expanded = false,
  agentSeed = 0,
) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const pts = expanded ? 21 : 13;
  const maxLvl = Math.max(...levels, 0);
  const hasSignal = maxLvl > 0.04 || status === "blocked";
  const phase = tick * 0.82;
  const builder = PathBuilder.stroke(expanded ? 1.6 : 1.35);

  const ghostSlot = tick % 48;
  const ghostEnvelope =
    status === "working" && hasSignal && ghostSlot >= 42 && ghostSlot <= 46
      ? [0.26, 0.56, 0.78, 0.56, 0.26][ghostSlot - 42]
      : 0;

  for (let i = 0; i < pts; i++) {
    const frac = i / (pts - 1);
    const xPct = `${Math.round(frac * 100)}%`;
    let yNorm = 0;
    if (status === "blocked") {
      yNorm = i % 2 === 0 ? 0.62 : -0.62;
    } else if (hasSignal) {
      const bandIdx = Math.min(EQ_BANDS - 1, Math.floor(frac * EQ_BANDS));
      const nextBand = Math.min(EQ_BANDS - 1, bandIdx + 1);
      const env = Math.sin(frac * Math.PI);
      const amp =
        ((levels[bandIdx] ?? 0) * 0.65 + (levels[nextBand] ?? 0) * 0.35) * (0.35 + 0.65 * env);
      const harmonic =
        Math.sin(phase + frac * Math.PI * 3.6) * 0.68 +
        Math.sin(phase * 1.9 - frac * Math.PI * 6.2) * 0.32;
      yNorm = Math.max(-0.92, Math.min(0.92, amp * harmonic * 1.15));
    }
    const yPct = `${Math.round(50 - yNorm * 42)}%`;
    if (i === 0) builder.move_to(xPct, yPct);
    else builder.line_to(xPct, yPct);
  }

  let strokeColor = p.lcdOff;
  if (status === "blocked") strokeColor = t.blocked;
  else if (maxLvl >= 0.78) strokeColor = p.lcdPeak;
  else if (maxLvl >= 0.5) strokeColor = p.lcdMid;
  else if (hasSignal) strokeColor = focused ? p.lcdPhosphor : p.lcdPhosphorDim;
  else if (status === "done") strokeColor = focused ? p.lcdDone : p.lcdPhosphorDim;

  let trace = ampPaintPath(builder.build(), Background.solid(strokeColor)).absolute().top(0)
    .left(0).size_full()
    .opacity((focused ? 0.96 : 0.7) * (ghostEnvelope > 0 ? 1 - ghostEnvelope * 0.55 : 1));

  if (status === "blocked") {
    trace = trace.id(`amp-pane-wave-blk-${paneId}`)
      .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
  }

  return div().relative().w(visW).h(maxH).overflow_hidden().when(expanded, (el) =>
      el.child(
          div().absolute().left(0).right(0).top(Math.round(maxH * 0.25)).h(1).bg(p.lcdOff).opacity(0.2),
        ).child(
          div().absolute().left(0).right(0).top(Math.round(maxH * 0.75)).h(1).bg(p.lcdOff).opacity(0.2),
        ),
    ).child(
      div().absolute().left(0).right(0).top(Math.floor(maxH / 2)).h(1).bg(p.lcdOff)
        .opacity(0.45),
    ).when(ghostEnvelope > 0, (el) =>
      el.child(
        div().absolute().top(0).left(0).size_full().child(
            renderFaceVis(paneId, status, focused, levels, tick, p, t, expanded, agentSeed, {
              ghost: true,
              ghostOpacity: ghostEnvelope * (focused ? 0.95 : 0.65),
            }),
          ),
      ),
    ).child(trace);
}

export function renderVuVis(paneId, status, focused, levels, peaks, p, t, expanded = false) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const segCount = expanded ? EXPANDED_VU_SEGMENTS : VU_SEGMENTS;
  const segW = expanded ? 4.5 : 2.5;
  const segH = expanded ? 10 : 5;
  const segPeakH = expanded ? 7 : 3.5;
  const segGap = expanded ? 1.5 : 1;

  const leftVal = Math.max(levels[0] ?? 0, levels[1] ?? 0, (levels[2] ?? 0) * 0.9);
  const rightVal = Math.max(levels[4] ?? 0, levels[5] ?? 0, levels[6] ?? 0);
  const leftPeak = Math.max(peaks[0] ?? 0, peaks[1] ?? 0, peaks[2] ?? 0);
  const rightPeak = Math.max(peaks[4] ?? 0, peaks[5] ?? 0, peaks[6] ?? 0);

  const row = (chKey, chLabel, val, pk) => {
    const lit =
      status === "blocked" ? segCount : val > 0.04 ? Math.max(1, Math.round(val * segCount)) : 0;
    const pkIdx = pk > 0.14 ? Math.min(segCount - 1, Math.round(pk * (segCount - 1))) : -1;
    let strip = h_flex().w(visW).h(expanded ? 12 : 6).items_center().justify_center()
      .gap(segGap).when(expanded, (el) =>
        el.child(
          div().w(7).flex_none().text_size(8).font_bold().text_color(p.lcdUnitIdle).child(chLabel),
        ),
      ).children(
        Array.from({ length: segCount }, (_, segIdx) => {
          const isLit = segIdx < lit;
          const isPeak = !isLit && segIdx === pkIdx && status !== "blocked";
          const frac = segIdx / Math.max(1, segCount - 1);
          let segColor = p.vfdSegmentOff;
          if (status === "blocked") {
            segColor = frac >= 0.72 ? t.blocked : p.lcdPeak;
          } else if (isLit || isPeak) {
            if (frac >= 0.92) segColor = t.blocked;
            else if (frac >= 0.78) segColor = p.lcdPeak;
            else if (frac >= 0.58) segColor = p.lcdMid;
            else segColor = focused ? p.lcdPhosphor : p.lcdPhosphorDim;
          } else if (status === "done" && segIdx === 0) {
            segColor = focused ? p.lcdDone : p.lcdPhosphorDim;
          }
          return div().w(segW).h(isPeak ? segPeakH : segH).rounded(0.5).bg(segColor)
            .opacity(isLit ? (focused ? 0.96 : 0.7) : isPeak ? 0.88 : 0.55);
        }),
      );
    if (status === "blocked") {
      strip = strip.id(`amp-pane-vu-blk-${paneId}-${chKey}`)
        .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
    }
    return strip;
  };

  return v_flex().w(visW).h(maxH).justify_center().gap(expanded ? 5 : 2)
    .child(row("l", "L", leftVal, leftPeak)).child(row("r", "R", rightVal, rightPeak));
}

export function renderSparkVis(paneId, status, focused, history, p, t, expanded = false) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const cols = expanded ? SPARK_COLS : COMPACT_SPARK_COLS;
  const slice = history.slice(-cols);
  const colW = expanded ? 4.5 : 2.5;
  const colGap = expanded ? 1.3 : 1;
  const minBar = expanded ? 3 : 2.5;

  return h_flex().w(visW).h(maxH).items_end().justify_center().gap(colGap).children(
      Array.from({ length: cols }, (_, idx) => {
        if (status === "blocked") {
          return div().id(`amp-pane-spk-blk-${paneId}-${idx}`).w(colW)
            .h(Math.round(maxH * (0.35 + ((idx * 3) % 7) * 0.09))).rounded(0.5)
            .bg(idx % 2 === 0 ? t.blocked : p.lcdPeak)
            .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
        }
        const val = slice[idx] ?? 0;
        const barH = Math.max(minBar, Math.round(minBar + val * (maxH - minBar)));
        const hasSignal = val > 0.04;
        const ageOpacity = 0.42 + (idx / Math.max(1, cols - 1)) * 0.56;
        const color = hasSignal
          ? eqBarColor(barH, p, maxH)
          : status === "done" && idx === cols - 1
            ? focused
              ? p.lcdDone
              : p.lcdPhosphorDim
            : p.lcdOff;
        return div().w(colW).h(barH).rounded(0.5).bg(color)
          .opacity((focused ? 1 : 0.7) * (hasSignal ? ageOpacity : 0.55));
      }),
    );
}

export function renderOffVis(status, focused, p, t, expanded = false) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const count = expanded ? EXPANDED_EQ_BANDS : EQ_BANDS;
  return h_flex().w(visW).h(maxH).items_center().justify_center().gap(expanded ? 1.8 : 1.5)
    .children(
      Array.from({ length: count }, (_, idx) =>
        div().w(expanded ? 6 : 3.5).h(2).rounded(0.5)
          .bg(status === "blocked" && idx % 2 === 0 ? t.blocked : p.lcdOff)
          .opacity(status === "blocked" ? 0.85 : focused ? 0.55 : 0.35),
      ),
    );
}

export function renderDissolveParticles(phase, seed, focused, p, expanded = false) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const cols = expanded ? 16 : 10;
  const rows = expanded ? 6 : 4;
  const density = [0, 0.72, 0.48, 0.24, 0.34, 0.16, 0.06][phase] ?? 0;
  return v_flex().absolute().top(0).left(0).w(visW).h(maxH).justify_center().items_center()
    .gap(expanded ? 3 : 1.5).children(
      Array.from({ length: rows }, (_, rIdx) =>
        h_flex().gap(expanded ? 3 : 1).children(
            Array.from({ length: cols }, (_, cIdx) => {
              const h = dotHash(phase, rIdx, cIdx, seed);
              const isSpark = h < density;
              const isHot = h < density * 0.35;
              const isEmber = h >= density * 0.72;
              const color = !isSpark
                ? "#00000000"
                : isHot
                  ? p.lcdPeak
                  : isEmber
                    ? p.lcdPhosphorDim
                    : p.lcdPhosphor;
              const op = !isSpark
                ? 0
                : (focused ? 1 : 0.72) * (phase <= 3 ? (isEmber ? 0.45 : 0.92) : 0.75);
              return div().w(expanded ? 2.5 : 2).h(expanded ? 2.5 : 2).rounded(0.5).bg(color)
                .opacity(op);
            }),
          ),
      ),
    );
}

export function lcdVisualizer(
  paneId,
  mode,
  status,
  focused,
  levels,
  peaks,
  history,
  tick,
  p,
  t,
  onCycle,
  morphFrame = 0,
  morphSeed = 0,
  expanded = false,
  agentSeed = 0,
) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const nextMode = VIS_MODES[(VIS_MODES.indexOf(mode) + 1) % VIS_MODES.length];
  const tip = `Visualizer: ${VIS_TITLES[mode] ?? mode} · click for ${VIS_TITLES[nextMode]}`;
  let inner;
  if (mode === "wave") {
    inner = renderWaveVis(paneId, status, focused, levels, tick, p, t, expanded, agentSeed);
  } else if (mode === "vu") {
    inner = renderVuVis(paneId, status, focused, levels, peaks, p, t, expanded);
  } else if (mode === "spark") {
    inner = renderSparkVis(paneId, status, focused, history, p, t, expanded);
  } else if (mode === "off") {
    inner = renderOffVis(status, focused, p, t, expanded);
  } else {
    inner = renderSpectrumVis(paneId, status, focused, levels, peaks, p, t, expanded);
  }

  const isDissolvingOut = morphFrame >= 1 && morphFrame <= 3;
  const isMaterializingIn = morphFrame >= 4 && morphFrame <= 6;
  const modeOpacity = isDissolvingOut
    ? 0.14
    : isMaterializingIn
      ? 0.45 + (morphFrame - 3) * 0.18
      : 1;

  return h_flex().id(`amp-eq-trigger-${paneId}`).relative().overflow_hidden().w(visW).h(maxH)
    .items_center().justify_center().flex_none().rounded(1.5).cursor_pointer().tooltip(tip)
    .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
      cx.stop_propagation();
      onCycle(cx);
    }).child(div().size_full().opacity(modeOpacity).child(inner))
    .when(morphFrame >= 1 && morphFrame <= 6, (el) =>
      el.child(renderDissolveParticles(morphFrame, morphSeed, focused, p, expanded)),
    );
}
