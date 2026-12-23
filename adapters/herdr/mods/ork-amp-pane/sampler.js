// Terminal-output spectrum sampler and WindowShade / Expanded layout height controls for `ork-amp-pane`.

import {
  agents,
  checking,
  focused,
  layout,
  props,
  run,
  setShared,
  settings,
  shared,
  terminalRows,
} from "herdr";

import {
  AMP_EXPAND_AT_KEY,
  AMP_SHADE_AT_KEY,
  AMP_STREAMING_KEY,
} from "./shared/amp-palette.js";
import {
  EQ_BANDS,
  EQ_MAX_H,
  EXPANDED_HEIGHT,
  formatClock,
  FULL_HEIGHT,
  SAMPLE_ROWS,
  SHADE_HEIGHT,
  SPARK_COLS,
  STREAM_HOLD_MS,
} from "./vfd.js";
import { getVisMode } from "./vis-meters.js";

function rowText(row) {
  if (!row?.cells) return "";
  let out = "";
  for (const cell of row.cells) {
    if (cell.text) out += cell.text;
  }
  return out.trimEnd();
}

function rowDiffScore(prev, next) {
  if (prev === next) return 0;
  const maxLen = Math.max(prev.length, next.length);
  if (maxLen === 0) return 0;
  const minLen = Math.min(prev.length, next.length);
  let diff = Math.abs(prev.length - next.length);
  for (let i = 0; i < minLen; i++) {
    if (prev.charCodeAt(i) !== next.charCodeAt(i)) diff += 1;
  }
  return diff;
}

export function setLayoutPaneHeight(height) {
  const root = layout();
  if (!root || typeof root !== "object") return;
  const clone = JSON.parse(JSON.stringify(root));
  let changed = false;
  const walk = (node) => {
    if (!node || typeof node !== "object") return;
    if (node.id === "main" && node.content?.pane?.header) {
      if (node.content.pane.header.height !== height) {
        node.content.pane.header.height = height;
        changed = true;
      }
    }
    if (Array.isArray(node.children)) node.children.forEach(walk);
  };
  walk(clone);
  if (changed) run("layout.set", { layout: clone });
}

export function getLayoutPaneHeight() {
  const root = layout();
  const findMain = (node) => {
    if (!node || typeof node !== "object") return null;
    if (node.id === "main") return node;
    for (const c of node.children ?? []) {
      const hit = findMain(c);
      if (hit) return hit;
    }
    return null;
  };
  const h = findMain(root)?.content?.pane?.header?.height;
  return typeof h === "number" ? h : FULL_HEIGHT;
}

export function isShadedLayout() {
  return getLayoutPaneHeight() <= SHADE_HEIGHT + 6;
}

export function isExpandedLayout() {
  return getLayoutPaneHeight() >= FULL_HEIGHT + 16;
}

function animateLayoutPaneHeight(from, target) {
  if (from === target) return;
  setLayoutPaneHeight(target);
}

export function toggleWindowShade(_cx = null, dedupe = false) {
  const now = Date.now();
  if (dedupe) {
    const last = Number(shared(AMP_SHADE_AT_KEY)) || 0;
    if (now - last < 200) return;
  }
  setShared(AMP_SHADE_AT_KEY, now);
  const from = getLayoutPaneHeight();
  const target = isShadedLayout() ? FULL_HEIGHT : SHADE_HEIGHT;
  animateLayoutPaneHeight(from, target);
}

export function toggleStatusExpand(_cx = null, dedupe = false) {
  const now = Date.now();
  if (dedupe) {
    const last = Number(shared(AMP_EXPAND_AT_KEY)) || 0;
    if (now - last < 200) return;
  }
  setShared(AMP_EXPAND_AT_KEY, now);
  const from = getLayoutPaneHeight();
  const target = isExpandedLayout() ? FULL_HEIGHT : EXPANDED_HEIGHT;
  animateLayoutPaneHeight(from, target);
}

export function publishPaneStreaming(view, next) {
  const paneId = props()?.pane;
  if (!paneId || checking()) return;
  if (view.publishedStreaming === next) return;
  view.publishedStreaming = next;
  const raw = shared(AMP_STREAMING_KEY);
  const map = raw && typeof raw === "object" && !Array.isArray(raw) ? { ...raw } : {};
  if (next) map[paneId] = true;
  else delete map[paneId];
  setShared(AMP_STREAMING_KEY, map);
}

export function samplePaneActivity(view, cx) {
  const paneId = props()?.pane;
  const paneInfo = view.displayedPane;
  const tab = focused()?.tab;
  if (!paneInfo || paneInfo.pane !== paneId || (tab && tab !== paneInfo.tab)) return;
  const termId = paneInfo?.terminal;
  if (!termId) return;

  const now = Date.now();
  const visMode = getVisMode(paneId);
  const isWorking = paneInfo.status === "working" || paneInfo.status === "blocked";
  const isResting =
    !isWorking &&
    now >= view.soloUntil &&
    !view.isTickerHovered &&
    view.levels.every((v) => v === 0) &&
    view.peaks.every((v) => v === 0);
  if (isResting) {
    view.idleSkip = (view.idleSkip + 1) % 6;
    if (view.idleSkip !== 0) return;
  } else {
    view.idleSkip = 0;
  }

  if (termId !== view.lastTerm) {
    view.lastTerm = termId;
    view.lastChurnAt = 0;
    view.levels.fill(0);
    view.peaks.fill(0);
    view.peakHold.fill(0);
    view.history.fill(0);
    view.prevTotal = null;
    view.prevLines = null;
  }

  const targets = Array.from({ length: EQ_BANDS }, () => 0);
  let hasChurn = false;

  if (visMode !== "off" || isWorking) {
    const head = terminalRows(termId, 0, 0);
    const total = head?.total ?? 0;
    const start = Math.max(0, total - SAMPLE_ROWS);
    const snap = total > 0 ? terminalRows(termId, start, Math.min(SAMPLE_ROWS, total)) : null;
    const lines = snap?.rows ? snap.rows.map(rowText) : [];

    if (view.prevLines !== null && view.prevTotal !== null) {
      const scrollDelta = Math.max(0, total - view.prevTotal);
      const count = lines.length;
      const bandChurn = [0, 0, 0, 0, 0];
      let peakRow = 0;
      let totalDiff = 0;

      for (let i = 0; i < count; i++) {
        const prevIdx = i + scrollDelta;
        const prev = prevIdx < view.prevLines.length ? view.prevLines[prevIdx] : "";
        const diff = rowDiffScore(prev, lines[i]);
        if (diff > 0) {
          totalDiff += diff;
          if (diff > peakRow) peakRow = diff;
          const bucket = Math.min(4, Math.floor((i * 5) / Math.max(1, count)));
          bandChurn[bucket] += diff;
        }
      }

      if (scrollDelta > 0 || totalDiff > 0) {
        hasChurn = true;
        if (scrollDelta > 0 || totalDiff >= 6) view.lastChurnAt = now;
        const norm = (val, scale) =>
          val <= 0 ? 0 : Math.min(1, Math.log1p(val) / Math.log1p(scale));
        targets[0] = norm(scrollDelta * 18 + totalDiff * 0.55, 135);
        targets[1] = norm(bandChurn[0] + bandChurn[1] * 0.45 + scrollDelta * 10, 90);
        targets[2] = norm(bandChurn[1] + bandChurn[2] * 0.6 + scrollDelta * 11, 100);
        targets[3] = norm(bandChurn[2] + bandChurn[3] * 0.55 + scrollDelta * 9, 100);
        targets[4] = norm(bandChurn[3] + bandChurn[4] * 0.5 + scrollDelta * 6, 90);
        targets[5] = norm(bandChurn[3] * 0.5 + bandChurn[4] * 1.2, 80);
        targets[6] = norm(peakRow * 1.45 + bandChurn[4] * 0.45, 62);
      }
    }

    view.prevTotal = total;
    view.prevLines = lines;
  }

  const shouldStream = paneInfo.status === "working" && now - view.lastChurnAt < STREAM_HOLD_MS;
  if (shouldStream !== view.publishedStreaming) {
    publishPaneStreaming(view, shouldStream);
  }

  if (now < view.soloUntil) {
    const remaining = (view.soloUntil - now) / 1650;
    const env = Math.min(1, remaining * 1.45);
    const step = view.soloStep;
    view.soloStep += 1;
    const kick = step % 4 === 0 ? 0.98 : step % 4 === 2 ? 0.62 : 0.25;
    const snare = step % 4 === 2 ? 0.96 : step % 4 === 3 ? 0.55 : 0.22;
    const sweep = (idx) => {
      const wave = 0.5 + 0.5 * Math.sin(step * 1.05 + idx * 0.95 + view.soloSeed * 2.1);
      const accent = idx <= 2 ? kick : idx >= 4 ? snare : (kick + snare) * 0.55;
      return Math.min(1, (0.28 + 0.52 * wave + 0.42 * accent) * env);
    };
    for (let i = 0; i < EQ_BANDS; i++) {
      targets[i] = Math.max(targets[i], sweep(i));
    }
    hasChurn = true;
  }

  view.tick = (view.tick + 1) % 240;
  if (paneInfo.status === "working" && !hasChurn) {
    const phase = view.tick * 0.35;
    for (let i = 0; i < EQ_BANDS; i++) {
      const base = i < 4 ? 0.13 : 0.08;
      const amp = i < 4 ? 0.085 : 0.06;
      targets[i] = Math.max(targets[i], base + amp * Math.sin(phase + i * 0.85));
    }
  }

  let maxEnergy = 0;
  for (let i = 0; i < EQ_BANDS; i++) {
    const cur = view.levels[i];
    const tgt = targets[i];
    const next = tgt > cur ? cur + (tgt - cur) * 0.8 : cur * 0.66;
    view.levels[i] = next < 0.025 ? 0 : next;
    if (view.levels[i] > maxEnergy) maxEnergy = view.levels[i];

    if (view.levels[i] >= view.peaks[i]) {
      view.peaks[i] = view.levels[i];
      view.peakHold[i] = 3;
    } else if (view.peakHold[i] > 0) {
      view.peakHold[i] -= 1;
    } else {
      view.peaks[i] = Math.max(0, view.peaks[i] - 0.09);
    }
  }

  view.history.push(maxEnergy);
  if (view.history.length > SPARK_COLS) view.history.shift();

  if (paneInfo.status !== view.lastStatus) {
    view.lastStatus = paneInfo.status;
    view.fallbackSince = now;
  }
  const liveAgent = agents().find((a) => a.pane === paneId || (termId && a.address === termId));
  const since =
    typeof liveAgent?.since === "number" && liveAgent.since > 0
      ? liveAgent.since
      : view.fallbackSince;
  const isActiveClock = paneInfo.status === "working" || paneInfo.status === "blocked";
  const elapsedMs = Math.max(0, now - since);
  const quantMs = isActiveClock ? elapsedMs : Math.floor(elapsedMs / 60_000) * 60_000;
  view.clockText = formatClock(quantMs);

  const shouldTick =
    Boolean(view.isTickerHovered) &&
    settings().reduce_motion !== true &&
    view.tickerOverflow === true;
  if (shouldTick) {
    view.tickerPhase += 1;
    if (view.tickerPhase >= 3 && view.tickerPhase % 2 === 0) view.tickerOffset += 1;
  } else if (view.tickerOffset !== 0 || view.tickerPhase !== 0) {
    view.tickerOffset = 0;
    view.tickerPhase = 0;
  }

  const waveTickKey = visMode === "wave" && maxEnergy > 0.04 ? `|w${view.tick}` : "";
  const historyKey =
    visMode === "spark" ? `|h${view.history.map((v) => Math.round(v * 10)).join(",")}` : "";
  const meterKey =
    visMode +
    "|" +
    view.levels.map((v) => Math.round(v * (EQ_MAX_H - 2))).join(",") +
    "|" +
    view.peaks.map((v) => Math.round(v * (EQ_MAX_H - 2))).join(",") +
    "|" +
    view.clockText +
    "|" +
    view.tickerOffset +
    waveTickKey +
    historyKey;
  if (meterKey !== view.lastMeterKey) {
    view.lastMeterKey = meterKey;
    cx.notify();
  }
}
