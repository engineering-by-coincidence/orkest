// XY-oscilloscope CRT vector face visualizer and shared band-sampling math for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Background, div, PathBuilder } from "gpui-kit";

import { ampPaintPath } from "./shared/amp-ui.js";
import { EQ_MAX_H, EXPANDED_VIS_H, EXPANDED_VIS_W, VIS_W } from "./vfd.js";

export function eqBarColor(px, p, maxH = EQ_MAX_H) {
  const ratio = maxH > 0 ? px / maxH : 0;
  if (ratio >= 0.86) return p.lcdPeak;
  if (ratio >= 0.64) return p.lcdMid;
  if (ratio >= 0.34) return p.lcdPhosphor;
  return p.lcdPhosphorDim;
}

export function sampleBand(arr, idx, count) {
  if (!arr || arr.length === 0) return 0;
  if (count <= arr.length) return arr[idx] ?? 0;
  const pos = (idx / Math.max(1, count - 1)) * (arr.length - 1);
  const lo = Math.floor(pos);
  const hi = Math.min(arr.length - 1, Math.ceil(pos));
  const frac = pos - lo;
  return (arr[lo] ?? 0) * (1 - frac) + (arr[hi] ?? 0) * frac;
}

export function faceSeed(name) {
  let h = 17;
  const s = String(name || "agent");
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) % 997;
  return h;
}

// Funky XY-oscilloscope CRT vector face (hidden-spectrogram synth vibe).
// Renders full-strength in FACE mode and as a brief periodic ghost apparition inside WAVE mode.
export function renderFaceVis(
  paneId,
  status,
  focused,
  levels,
  tick,
  p,
  t,
  expanded = false,
  agentSeed = 0,
  { ghost = false, ghostOpacity = 0.65 } = {},
) {
  const visW = expanded ? EXPANDED_VIS_W : VIS_W;
  const maxH = expanded ? EXPANDED_VIS_H : EQ_MAX_H;
  const maxLvl = Math.max(...levels, 0);
  const energy = status === "blocked" ? 0.9 : maxLvl;
  const isWorking = status === "working" || status === "blocked" || energy > 0.08;

  const px = (x) => `${Math.max(2, Math.min(98, x)).toFixed(1)}%`;
  const py = (y) => `${Math.max(2, Math.min(98, y)).toFixed(1)}%`;

  const jx =
    (Math.sin(tick * 2.3 + agentSeed) * 0.9 + Math.cos(tick * 4.1) * 0.4) * (0.2 + energy * 1.1);
  const jy = Math.cos(tick * 1.7 + agentSeed) * 0.8 * (0.18 + energy * 0.85);
  const scanX = isWorking ? Math.sin(tick * 0.42 + agentSeed) * (expanded ? 2.4 : 3.2) : 0;
  const isBlink = !ghost && status !== "blocked" && tick % 27 === 0;

  let beamColor = focused ? p.lcdPhosphor : p.lcdPhosphorDim;
  if (status === "blocked") beamColor = t.blocked;
  else if (status === "done") beamColor = focused ? p.lcdDone : p.lcdPhosphorDim;
  else if (!isWorking && !ghost) beamColor = p.lcdPhosphorDim;

  const mouthColor =
    status === "blocked" ? t.blocked : energy >= 0.68 || ghost ? p.lcdPeak : beamColor;

  const headStroke = PathBuilder.stroke(expanded ? 1.25 : 1.05);
  const glowStroke = expanded ? PathBuilder.stroke(3) : null;
  const mouthStroke = PathBuilder.stroke(expanded ? 1.4 : 1.15);

  const addSeg = (builder, pts, close = false) => {
    pts.forEach(([x, y], i) => {
      if (i === 0) builder.move_to(px(x + jx), py(y + jy));
      else builder.line_to(px(x + jx), py(y + jy));
    });
    if (close) builder.close();
  };

  if (expanded) {
    const headPoly = [
      [35, 22],
      [65, 22],
      [73, 35],
      [73, 73],
      [64, 90],
      [36, 90],
      [27, 73],
      [27, 35],
    ];
    addSeg(headStroke, headPoly, true);
    if (glowStroke) addSeg(glowStroke, headPoly, true);

    const style = agentSeed % 4;
    if (style === 0) {
      addSeg(headStroke, [[42, 22], [41, 9]]);
      addSeg(headStroke, [[50, 22], [50, 4]]);
      addSeg(headStroke, [[58, 22], [59, 9]]);
      addSeg(headStroke, [[22, 48], [27, 48]]);
      addSeg(headStroke, [[73, 48], [78, 48]]);
    } else if (style === 1) {
      addSeg(headStroke, [[41, 22], [34, 6]]);
      addSeg(headStroke, [[59, 22], [66, 6]]);
      addSeg(headStroke, [[23, 52], [27, 45]]);
      addSeg(headStroke, [[77, 52], [73, 45]]);
    } else if (style === 2) {
      addSeg(headStroke, [[50, 22], [50, 12]]);
      addSeg(headStroke, [[50, 4], [54, 9], [50, 14], [46, 9]], true);
    } else {
      addSeg(headStroke, [[28, 33], [22, 11], [37, 22]]);
      addSeg(headStroke, [[72, 33], [78, 11], [63, 22]]);
    }

    const leftEyeX = 41 + scanX;
    const rightEyeX = 59 + scanX;
    const eyeStyle = agentSeed % 3;
    const drawEye = (cx, isRight) => {
      if (isBlink) {
        addSeg(headStroke, [[cx - 4.5, 47], [cx + 4.5, 47]]);
      } else if (status === "blocked") {
        addSeg(headStroke, [[cx - 4, 41], [cx + 4, 52]]);
        addSeg(headStroke, [[cx + 4, 41], [cx - 4, 52]]);
      } else if (status === "done") {
        addSeg(headStroke, [[cx - 4.5, 49], [cx, 41], [cx + 4.5, 49]]);
      } else if (!isWorking && !ghost) {
        addSeg(headStroke, [[cx - 4.5, 45], [cx + 4.5, 45]]);
        addSeg(headStroke, [[cx - 1.5, 49], [cx + 1.5, 49]]);
      } else if (eyeStyle === 1) {
        const h = 6 + energy * 2.5;
        addSeg(headStroke, [[cx, 46 - h], [cx + 4.5, 46], [cx, 46 + h], [cx - 4.5, 46]], true);
      } else if (eyeStyle === 2) {
        const tilt = isRight ? -1 : 1;
        addSeg(
          headStroke,
          [
            [cx - 4.8, 45 - tilt * 2.5],
            [cx + 4.8, 45 + tilt * 2.5],
            [cx, 51],
          ],
          true,
        );
      } else {
        addSeg(headStroke, [[cx - 5, 49], [cx, 39], [cx + 5, 49]]);
        addSeg(headStroke, [[cx - 1.2, 47], [cx + 1.2, 47]]);
      }
    };
    drawEye(leftEyeX, false);
    drawEye(rightEyeX, true);

    const grinPts = 11;
    const mouthLine = [];
    for (let i = 0; i < grinPts; i++) {
      const u = i / (grinPts - 1);
      const x = 34 + u * 32;
      const smileCurve = 63 + Math.sin(u * Math.PI) * 14;
      const bandVal = sampleBand(levels, i, grinPts);
      const teethAmp =
        (0.15 + bandVal * 0.85 + (ghost ? 0.35 : 0)) * (i > 0 && i < grinPts - 1 ? 6.5 : 0);
      const wave = Math.sin(tick * 1.85 + i * 2.15 + agentSeed) * teethAmp;
      mouthLine.push([x, smileCurve + wave]);
    }
    addSeg(mouthStroke, mouthLine);
    if (energy > 0.25 || ghost) {
      addSeg(mouthStroke, [[35, 63], [50, 68 - energy * 3], [65, 63]]);
    }
  } else {
    addSeg(headStroke, [[18, 36], [30, 12], [70, 12], [82, 36]]);
    const leftX = 36 + scanX;
    const rightX = 64 + scanX;
    if (isBlink) {
      addSeg(headStroke, [[leftX - 5, 44], [leftX + 5, 44]]);
      addSeg(headStroke, [[rightX - 5, 44], [rightX + 5, 44]]);
    } else if (status === "blocked") {
      addSeg(headStroke, [[leftX - 4, 34], [leftX + 4, 54]]);
      addSeg(headStroke, [[leftX + 4, 34], [leftX - 4, 54]]);
      addSeg(headStroke, [[rightX - 4, 34], [rightX + 4, 54]]);
      addSeg(headStroke, [[rightX + 4, 34], [rightX - 4, 54]]);
    } else {
      addSeg(headStroke, [[leftX - 4, 48], [leftX, 34], [leftX + 4, 48]]);
      addSeg(headStroke, [[rightX - 4, 48], [rightX, 34], [rightX + 4, 48]]);
    }
    const grinPts = 7;
    const mouthLine = [];
    for (let i = 0; i < grinPts; i++) {
      const u = i / (grinPts - 1);
      const x = 22 + u * 56;
      const smileCurve = 66 + Math.sin(u * Math.PI) * 20;
      const bandVal = sampleBand(levels, i, grinPts);
      const wave =
        i > 0 && i < grinPts - 1
          ? Math.sin(tick * 1.9 + i * 2.2) * (1.8 + bandVal * 9 + (ghost ? 4 : 0))
          : 0;
      mouthLine.push([x, smileCurve + wave]);
    }
    addSeg(mouthStroke, mouthLine);
  }

  const baseOpacity = ghost ? ghostOpacity : focused ? 0.96 : 0.72;
  let faceLayer = div().relative().w(visW).h(maxH).overflow_hidden().when(!ghost, (el) =>
      el.child(
          div().absolute().left(0).right(0).top(Math.floor(maxH / 2)).h(1).bg(p.lcdOff)
            .opacity(0.22),
        ).child(
          div().absolute().top(0).bottom(0).left(Math.floor(visW / 2)).w(1).bg(p.lcdOff)
            .opacity(0.22),
        ),
    ).when(Boolean(glowStroke), (el) =>
      el.child(
        ampPaintPath(glowStroke.build(), Background.solid(p.lcdPhosphorDim)).absolute().top(0)
          .left(0).size_full().opacity(baseOpacity * 0.3),
      ),
    ).child(
      ampPaintPath(headStroke.build(), Background.solid(beamColor)).absolute().top(0).left(0)
        .size_full().opacity(baseOpacity),
    ).child(
      ampPaintPath(mouthStroke.build(), Background.solid(mouthColor)).absolute().top(0).left(0)
        .size_full().opacity(baseOpacity),
    );

  if (status === "blocked" && !ghost) {
    faceLayer = faceLayer.id(`amp-pane-face-blk-${paneId}`)
      .loop("opacity", { from: 0.35, to: 1, period: 850, easing: "ease-in-out" });
  }
  return faceLayer;
}
