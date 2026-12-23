// VFD dot-matrix clock, transport indicator, fuel matrix, and recessed glass cutout for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { Background, div } from "gpui-kit";

import { AMP_FULL_RECT, ampPaintPath } from "./shared/amp-ui.js";

export const PHOSPHOR_PRESETS = ["default", "amber", "cyan", "ice"];
export const PHOSPHOR_LABELS = { default: "GRN", amber: "GOLD", cyan: "CYAN", ice: "ICE" };

export const EQ_BANDS = 7;
export const EQ_MAX_H = 14;
export const VIS_W = 34;
export const EXPANDED_VIS_W = 92;
export const EXPANDED_VIS_H = 38;
export const EXPANDED_EQ_BANDS = 12;
export const VU_SEGMENTS = 10;
export const EXPANDED_VU_SEGMENTS = 14;
export const SPARK_COLS = 16;
export const COMPACT_SPARK_COLS = 10;
export const VIS_MODES = ["spectrum", "wave", "vu", "spark", "off"];
export const VIS_LABELS = {
  spectrum: "SPEC",
  wave: "WAVE",
  vu: "VU",
  spark: "TAPE",
  off: "OFF",
};
export const VIS_TITLES = {
  spectrum: "Spectrum Analyzer",
  wave: "Oscilloscope",
  vu: "Stereo VU Meter",
  spark: "Activity Tape",
  off: "Off",
};
export const SAMPLE_ROWS = 20;
export const SAMPLE_MS = 160;
export const STREAM_HOLD_MS = 2200;
export const FULL_HEIGHT = 54;
export const EXPANDED_HEIGHT = 104;
export const SHADE_HEIGHT = 30;
export const SECONDARY = 11.5;

export function middleElide(text, maxChars) {
  const str = String(text ?? "");
  const limit = Math.max(7, Math.floor(maxChars));
  if (str.length <= limit) return str;
  const keep = limit - 1;
  const head = Math.ceil(keep * 0.55);
  const tail = keep - head;
  return `${str.slice(0, head)}…${str.slice(str.length - tail)}`;
}

// Tall condensed 4x7 / 5x7 VFD / hi-fi car-radio dot-matrix font (1:2 slender aspect ratio).
export const DOT_FONT = Object.freeze({
  "0": ["0110", "1001", "1001", "1001", "1001", "1001", "0110"],
  "1": ["0010", "0110", "0010", "0010", "0010", "0010", "0111"],
  "2": ["0110", "1001", "0001", "0010", "0100", "1000", "1111"],
  "3": ["0110", "1001", "0001", "0010", "0001", "1001", "0110"],
  "4": ["0010", "0110", "1010", "1010", "1111", "0010", "0010"],
  "5": ["1111", "1000", "1110", "0001", "0001", "1001", "0110"],
  "6": ["0110", "1000", "1000", "1110", "1001", "1001", "0110"],
  "7": ["1111", "0001", "0010", "0010", "0100", "0100", "0100"],
  "8": ["0110", "1001", "1001", "0110", "1001", "1001", "0110"],
  "9": ["0110", "1001", "1001", "0111", "0001", "0001", "0110"],
  A: ["0110", "1001", "1001", "1111", "1001", "1001", "1001"],
  B: ["1110", "1001", "1001", "1110", "1001", "1001", "1110"],
  C: ["0110", "1001", "1000", "1000", "1000", "1001", "0110"],
  D: ["1110", "1001", "1001", "1001", "1001", "1001", "1110"],
  E: ["1111", "1000", "1000", "1110", "1000", "1000", "1111"],
  F: ["1111", "1000", "1000", "1110", "1000", "1000", "1000"],
  G: ["0110", "1001", "1000", "1011", "1001", "1001", "0110"],
  H: ["1001", "1001", "1001", "1111", "1001", "1001", "1001"],
  I: ["111", "010", "010", "010", "010", "010", "111"],
  J: ["0011", "0001", "0001", "0001", "1001", "1001", "0110"],
  K: ["1001", "1001", "1010", "1100", "1010", "1001", "1001"],
  L: ["1000", "1000", "1000", "1000", "1000", "1000", "1111"],
  M: ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
  N: ["1001", "1101", "1101", "1011", "1011", "1001", "1001"],
  O: ["0110", "1001", "1001", "1001", "1001", "1001", "0110"],
  P: ["1110", "1001", "1001", "1110", "1000", "1000", "1000"],
  Q: ["0110", "1001", "1001", "1001", "1011", "1001", "0111"],
  R: ["1110", "1001", "1001", "1110", "1010", "1001", "1001"],
  S: ["0111", "1000", "1000", "0110", "0001", "0001", "1110"],
  T: ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
  U: ["1001", "1001", "1001", "1001", "1001", "1001", "0110"],
  V: ["10001", "10001", "10001", "10001", "10001", "01010", "00100"],
  W: ["10001", "10001", "10001", "10101", "10101", "11011", "10001"],
  X: ["1001", "1001", "0110", "0110", "0110", "1001", "1001"],
  Y: ["10001", "10001", "01010", "00100", "00100", "00100", "00100"],
  Z: ["1111", "0001", "0010", "0100", "1000", "1000", "1111"],
  h: ["1000", "1000", "1110", "1001", "1001", "1001", "1001"],
  "-": ["0000", "0000", "0000", "1111", "0000", "0000", "0000"],
  ":": ["0", "0", "1", "0", "1", "0", "0"],
  ".": ["0", "0", "0", "0", "0", "0", "1"],
  "%": ["11001", "11010", "00010", "00100", "01000", "01011", "10011"],
  "<": ["0001", "0010", "0100", "1000", "0100", "0010", "0001"],
  ">": ["1000", "0100", "0010", "0001", "0010", "0100", "1000"],
  "+": ["000", "010", "010", "111", "010", "010", "000"],
  "!": ["0110", "0110", "0110", "0110", "0000", "0110", "0110"],
  "▶": ["1000", "1100", "1110", "1111", "1110", "1100", "1000"],
  "❚": ["1001", "1001", "1001", "1001", "1001", "1001", "1001"],
  "■": ["0000", "1111", "1111", "1111", "1111", "1111", "0000"],
  " ": ["00", "00", "00", "00", "00", "00", "00"],
});

export function formatClock(ms) {
  if (!Number.isFinite(ms) || ms < 0) return "--:--";
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  if (mins >= 60) {
    const hrs = Math.min(99, Math.floor(mins / 60));
    const remMin = mins % 60;
    return `${String(hrs).padStart(2, "0")}h${String(remMin).padStart(2, "0")}`;
  }
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function dotHash(charIdx, rowIdx, colIdx, seed = 0) {
  const n = (charIdx * 37 + rowIdx * 17 + colIdx * 13 + seed * 29 + 7) % 97;
  return ((n * 53) % 97) / 97;
}

export function dotGlyph(
  ch,
  litColor,
  ghostColor,
  litOpacity,
  charIdx = 0,
  morph = null,
  { dotSize = 1.4, rowGap = 0.55, colGap = 0.55, ghostOpacity = 0.16 } = {},
) {
  const rows = DOT_FONT[ch] ?? DOT_FONT["-"];
  return v_flex().flex_none().gap(rowGap).children(
      rows.map((row, rIdx) =>
        h_flex().gap(colGap).children(
            Array.from(row, (bit, cIdx) => {
              let color = bit === "1" ? litColor : ghostColor;
              let opacity = bit === "1" ? litOpacity : ghostOpacity;
              if (morph && bit === "1") {
                const h = dotHash(charIdx, rIdx, cIdx, morph.seed) * 0.76 + (rIdx / 7) * 0.24;
                if (morph.dir === "in") {
                  if (morph.progress < h) {
                    color = ghostColor;
                    opacity = ghostOpacity;
                  } else if (morph.progress < h + 0.18) {
                    color = morph.sparkColor;
                    opacity = litOpacity;
                  }
                } else if (morph.dir === "out") {
                  if (morph.progress >= h + 0.16) {
                    color = ghostColor;
                    opacity = ghostOpacity;
                  } else if (morph.progress >= h) {
                    color = morph.emberColor;
                    opacity = litOpacity * 0.42;
                  }
                }
              }
              return div().size(dotSize).rounded_full().bg(color).opacity(opacity);
            }),
          ),
      ),
    );
}

// Compact 2x5 square-pitch VFD dot-matrix fuel gauge matching Bay 1's 1.4px dot grid.
export function vfdFuelMatrix(pct, litColor, ghostColor, focused) {
  const rows = 5;
  const litRows =
    pct == null ? 0 : pct <= 0 ? 0 : Math.max(1, Math.round((Math.min(100, pct) / 100) * rows));
  return v_flex().flex_none().gap(0.6).children(
      Array.from({ length: rows }, (_, idx) => {
        const fromBottom = rows - 1 - idx;
        const isLit = fromBottom < litRows;
        return h_flex().gap(0.6).children([0, 1].map(() =>
            div().size(1.4).rounded_full().bg(isLit ? litColor : ghostColor)
              .opacity(isLit ? (focused ? 0.96 : 0.72) : 0.24),
          ));
      }),
    );
}

// Vertical 5-dot VFD matrix separator echoing Bay 1's circular dot pitch.
export function vfdDotDivider(color, focused) {
  return v_flex().flex_none().items_center().justify_center().gap(1.25).children(
      Array.from({ length: 5 }, () =>
        div().size(1.35).rounded_full().bg(color).opacity(focused ? 0.62 : 0.42),
      ),
    );
}

// Dot-matrix VFD transport indicator matching the 13.1px square-pitch height of the radio clock.
export function lcdTransport(paneId, status, focused, p, t) {
  if (status === "working") {
    return h_flex().w(7.5).h(EQ_MAX_H).flex_none().items_center().justify_center()
      .tooltip("Working")
      .child(dotGlyph("▶", focused ? p.lcdPhosphor : p.lcdPhosphorDim, p.lcdOff, focused ? 1 : 0.85));
  }
  if (status === "blocked") {
    return h_flex().id(`amp-tr-blk-${paneId}`).w(7.5).h(EQ_MAX_H).flex_none().items_center()
      .justify_center().tooltip("Blocked · needs attention")
      .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" })
      .child(dotGlyph("!", t.blocked, p.lcdOff, 1));
  }
  if (status === "done") {
    return h_flex().w(7.5).h(EQ_MAX_H).flex_none().items_center().justify_center()
      .tooltip("Done")
      .child(dotGlyph("■", focused ? p.lcdDone : p.lcdPhosphorDim, p.lcdOff, focused ? 0.95 : 0.78));
  }
  return h_flex().w(7.5).h(EQ_MAX_H).flex_none().items_center().justify_center()
    .tooltip("Idle / Paused").child(dotGlyph("❚", p.lcdPeak, p.lcdOff, focused ? 0.95 : 0.65));
}

export function tickerSlice(text, offset, capacity) {
  if (!text || text.length <= capacity || offset <= 0) return text;
  const loop = `${text}   ···   `;
  const idx = offset % loop.length;
  return (loop.slice(idx) + loop.slice(0, idx)).slice(0, Math.max(capacity + 6, text.length));
}

// Fixed-width 4x7 / 5x7 slender radio VFD dot-matrix clock (zero horizontal shift).
export function lcdClock(text, status, focused, p, t, flashLabel, flashFrame = 0, flashSeed = 0) {
  let clockColor = focused ? p.lcdUnitFocus : p.lcdUnitIdle;
  if (status === "working") clockColor = focused ? p.lcdPhosphor : p.lcdPhosphorDim;
  else if (status === "blocked") clockColor = t.blocked;
  else if (status === "done") clockColor = focused ? p.lcdDone : p.lcdPhosphorDim;
  const litOpacity = focused ? 1 : 0.92;

  let display = text;
  let litColor = clockColor;
  let morph = null;

  if (flashLabel) {
    if (flashFrame <= 3) {
      display = flashLabel.toUpperCase();
      litColor = p.lcdPeak;
      morph = {
        dir: "in",
        progress: flashFrame / 3,
        sparkColor: p.lcdInkFocus,
        emberColor: p.lcdMid,
        seed: flashSeed,
      };
    } else if (flashFrame <= 15) {
      display = flashLabel.toUpperCase();
      litColor = p.lcdPeak;
    } else if (flashFrame <= 23) {
      display = flashLabel.toUpperCase();
      litColor = p.lcdPeak;
      morph = {
        dir: "out",
        progress: (flashFrame - 15) / 8,
        sparkColor: p.lcdInkFocus,
        emberColor: p.lcdMid,
        seed: flashSeed,
      };
    } else {
      display = text;
      litColor = clockColor;
      morph = {
        dir: "in",
        progress: (flashFrame - 23) / 3,
        sparkColor: p.lcdPhosphor,
        emberColor: p.lcdPhosphorDim,
        seed: flashSeed + 1,
      };
    }
  }

  const chars = Array.from(display);
  const isDense = chars.length >= 5 && !display.includes(":");

  return h_flex().flex_none().w(40).h(EQ_MAX_H).items_center().justify_center()
    .gap(isDense ? 0.9 : 1.75).tooltip(`Elapsed: ${text}`)
    .children(chars.map((ch, idx) => dotGlyph(ch, litColor, p.lcdOff, litOpacity, idx, morph)));
}

// Recessed smoked-obsidian VFD glass cutout machined into the anodized faceplate.
export function vfdCutout(focused, p, build, { flex = false, h = 25, warn = false } = {}) {
  let frame = div().rounded(2).border_r_1().border_b_1()
    .border_color(warn ? p.lcdWarningBorder : focused ? p.lcdInsetLight : p.switchBorder);
  if (h != null) frame = frame.h(h);
  else frame = frame.h_full();
  if (flex) frame = frame.flex_1().min_w(0);
  else frame = frame.flex_none();
  const bay = h_flex().relative().size_full().overflow_hidden().rounded(2).border_t_1()
    .border_l_1().border_color(warn ? p.lcdWarningBorder : p.lcdInsetDark).bg(p.lcdBg).child(
      ampPaintPath(AMP_FULL_RECT, Background.linear_gradient(180, p.vfdGlassTop, p.vfdGlassBot))
        .absolute().top(0).left(0).size_full(),
    ).child(div().absolute().top(0).left(0).right(0).h(1).bg(p.vfdGlassSheen))
    .child(div().absolute().bottom(0).left(0).right(0).h(1).bg(p.vfdGlassWarmGlow));
  return frame.child(build(bay));
}
