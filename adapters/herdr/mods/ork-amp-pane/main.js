// Winamp-inspired GPUI Agent Bar (`ork-amp-pane`) for Herdr Desktop (`layouts/ork-amp.json`).
// Theme-aware brushed faceplate + WindowShade compact mode + live terminal-activity
// 5-mode visualizer + dot-matrix MM:SS clock + quota chips.

import { div, View } from "gpui-kit";
import {
  agents,
  checking,
  focused,
  window as herdrWindow,
  nextCommand,
  panes,
  props,
  setShared,
  settings,
  shared,
  terminals,
  theme,
} from "herdr";

import { renderFullOrExpandedPaneDeck, renderShadedPaneDeck } from "./pane-deck.js";
import {
  isAgentPane,
  paneContext,
  renderPlainShellHeader,
  renderProgramIcon,
  resolvePaneStatus,
} from "./pane-widgets.js";
import {
  isExpandedLayout,
  isShadedLayout,
  publishPaneStreaming,
  samplePaneActivity,
  toggleStatusExpand,
  toggleWindowShade,
} from "./sampler.js";
import {
  AMP_PHOSPHOR_AT_KEY,
  AMP_PHOSPHOR_KEY,
  ampMonoFont,
  resolveAmpPalette,
} from "./shared/amp-palette.js";
import {
  isRemoteTerminal,
  martianColorKey,
  parseAgentIdentity,
  programInk,
  repoBasename,
  shortMartianName,
  shownEffort,
  taskCaption,
  taskLinks,
} from "./shared/identity.js";
import { renderDetails } from "./shared/pane-details.js";
import { paneUsage, terminalUsage } from "./shared/quota-live.js";
import { readPaneQuota, stopPaneQuota } from "./shared/remote-quota.js";
import { checkShell, stopShellCheck } from "./shared/resume.js";
import { isWaiting } from "./shared/worker.js";
import {
  EQ_BANDS,
  formatClock,
  FULL_HEIGHT,
  middleElide,
  PHOSPHOR_LABELS,
  PHOSPHOR_PRESETS,
  SAMPLE_MS,
  SHADE_HEIGHT,
  SPARK_COLS,
  tickerSlice,
  VIS_LABELS,
  VIS_MODES,
  VIS_W,
} from "./vfd.js";
import { faceSeed } from "./vis-face.js";
import { getVisMode, setPaneVisMode } from "./vis-meters.js";

export { isAgentPane, paneContext, paneUsage, taskCaption, taskLinks, terminalUsage };

export default class AmpPane extends View {
  init(initial, cx) {
    if (!initial?.forPane && (initial?.role || props()?.role) === "details") {
      this.details = new Map();
      if (!checking()) this.startCommandLoop(cx);
      return;
    }
    this.paneId = initial?.forPane;
    this.isTickerHovered = false;
    this.isCopied = false;
    this.barWidth = 720;
    this.barHeight = FULL_HEIGHT;
    this.copyTimer = null;
    this.flashTimer = null;
    this.flashLabel = "";
    this.flashFrame = 0;
    this.flashSeed = 0;
    this.visMorphTimer = null;
    this.visMorphFrame = 0;
    this.visMorphSeed = 0;
    this.tickerOffset = 0;
    this.tickerTask = "";
    this.tickerPhase = 0;
    this.isDisposed = false;
    this.sampler = null;
    this.idleSkip = 0;
    this.lastTerm = null;
    this.prevTotal = null;
    this.prevLines = null;
    this.levels = Array.from({ length: EQ_BANDS }, () => 0);
    this.peaks = Array.from({ length: EQ_BANDS }, () => 0);
    this.peakHold = Array.from({ length: EQ_BANDS }, () => 0);
    this.history = Array.from({ length: SPARK_COLS }, () => 0);
    this.tick = 0;
    this.lastMeterKey = "";
    this.lastStatus = null;
    this.fallbackSince = Date.now();
    this.clockText = "--:--";
    this.lastChurnAt = 0;
    this.publishedStreaming = false;
    this.soloUntil = 0;
    this.soloStep = 0;
    this.soloSeed = 0;
    if (!checking() && !this.paneId) {
      this.startSampler(cx);
      this.startCommandLoop(cx);
    }
  }

  close() {
    if (this.details) {
      this.isDisposed = true;
      for (const child of this.details.values()) child.close();
      this.details.clear();
      return;
    }
    stopShellCheck(this);
    stopPaneQuota(this);
    this.isDisposed = true;
    this.copyTimer?.cancel?.();
    this.copyTimer = null;
    this.flashTimer?.cancel?.();
    this.flashTimer = null;
    this.visMorphTimer?.cancel?.();
    this.visMorphTimer = null;
    this.stopSampler();
    if (this.publishedStreaming) publishPaneStreaming(this, false);
  }

  flashVfdLabel(label, cx, ms = 1040) {
    this.flashLabel = label;
    this.flashSeed = (this.flashSeed + 1) % 31;
    this.flashTimer?.cancel?.();
    if (settings().reduce_motion === true) {
      this.flashFrame = 8;
      this.flashTimer = cx.timer.after(ms, (timerCx) => {
        if (this.isDisposed) return;
        this.flashLabel = "";
        this.flashFrame = 0;
        timerCx.notify();
      });
      return;
    }
    this.flashFrame = 0;
    this.flashTimer = cx.timer.every(40, (timerCx) => {
      if (this.isDisposed) {
        this.flashTimer?.cancel?.();
        this.flashTimer = null;
        return;
      }
      this.flashFrame += 1;
      if (this.flashFrame > 26) {
        this.flashTimer?.cancel?.();
        this.flashTimer = null;
        this.flashLabel = "";
        this.flashFrame = 0;
      }
      timerCx.notify();
    });
  }

  triggerVisDissolve(cx) {
    this.visMorphTimer?.cancel?.();
    if (settings().reduce_motion === true) {
      this.visMorphFrame = 0;
      return;
    }
    this.visMorphSeed = (this.visMorphSeed + 1) % 31;
    this.visMorphFrame = 1;
    this.visMorphTimer = cx.timer.every(40, (timerCx) => {
      if (this.isDisposed) {
        this.visMorphTimer?.cancel?.();
        this.visMorphTimer = null;
        return;
      }
      this.visMorphFrame += 1;
      if (this.visMorphFrame > 6) {
        this.visMorphTimer?.cancel?.();
        this.visMorphTimer = null;
        this.visMorphFrame = 0;
      }
      timerCx.notify();
    });
  }

  cycleVisualizer(cx, paneId = props()?.pane) {
    if (!paneId) return;
    const cur = getVisMode(paneId);
    const next = VIS_MODES[(VIS_MODES.indexOf(cur) + 1) % VIS_MODES.length];
    setPaneVisMode(paneId, next);
    this.flashVfdLabel(VIS_LABELS[next] ?? next.toUpperCase(), cx);
    this.triggerVisDissolve(cx);
    if (next !== "off") {
      this.triggerVisBurst(cx, 1650);
    } else {
      this.soloUntil = 0;
      this.lastMeterKey = "";
      cx.notify();
    }
  }

  cyclePhosphor(cx, dedupe = false) {
    const now = Date.now();
    if (dedupe) {
      const last = Number(shared(AMP_PHOSPHOR_AT_KEY)) || 0;
      if (now - last < 200) {
        const cur =
          typeof shared(AMP_PHOSPHOR_KEY) === "string" ? shared(AMP_PHOSPHOR_KEY) : "default";
        this.flashVfdLabel(PHOSPHOR_LABELS[cur] ?? "GRN", cx);
        this.triggerVisDissolve(cx);
        cx.notify();
        return;
      }
    }
    setShared(AMP_PHOSPHOR_AT_KEY, now);
    const cur =
      typeof shared(AMP_PHOSPHOR_KEY) === "string" ? shared(AMP_PHOSPHOR_KEY) : "default";
    const next = PHOSPHOR_PRESETS[(PHOSPHOR_PRESETS.indexOf(cur) + 1) % PHOSPHOR_PRESETS.length];
    setShared(AMP_PHOSPHOR_KEY, next);
    this.flashVfdLabel(PHOSPHOR_LABELS[next] ?? "GRN", cx);
    this.triggerVisDissolve(cx);
    this.triggerVisBurst(cx, 1200);
  }

  startCommandLoop(cx) {
    cx.spawn(async (asyncCx) => {
      while (!this.isDisposed) {
        const command = await nextCommand();
        if (this.isDisposed) return;
        if (command === "shade") {
          toggleWindowShade(asyncCx, true);
          asyncCx.notify();
        } else if (command === "expand") {
          toggleStatusExpand(asyncCx, true);
          asyncCx.notify();
        } else if (command === "vis") {
          const id = focused()?.pane;
          if (this.details) this.details.get(id)?.cycleVisualizer(asyncCx, id);
          else if (id && props()?.pane === id) this.cycleVisualizer(asyncCx, id);
        } else if (command === "phosphor") {
          if (this.details) {
            for (const child of this.details.values()) child.cyclePhosphor(asyncCx, true);
          } else this.cyclePhosphor(asyncCx, true);
        }
      }
    });
  }

  stopSampler() {
    this.sampler?.cancel?.();
    this.sampler = null;
  }

  triggerVisBurst(cx, durationMs = 2200) {
    const now = Date.now();
    this.soloUntil = now + durationMs;
    this.soloStep = 0;
    this.soloSeed = (this.soloSeed + 1) % 3;
    const burst = [0.94, 1, 0.84, 0.92, 0.78, 0.88, 0.72];
    for (let i = 0; i < EQ_BANDS; i++) {
      this.levels[i] = burst[(i + this.soloSeed) % EQ_BANDS];
      this.peaks[i] = Math.max(this.peaks[i], this.levels[i]);
      this.peakHold[i] = 4;
    }
    this.history.push(0.92);
    if (this.history.length > SPARK_COLS) this.history.shift();
    this.lastMeterKey = "";
    this.startSampler(cx);
    cx.notify();
  }

  startSampler(cx) {
    if (this.sampler || this.isDisposed || checking()) return;
    this.sampler = cx.timer.every(SAMPLE_MS, (timerCx) => {
      if (this.isDisposed || !herdrWindow()?.visible) {
        this.stopSampler();
        return;
      }
      samplePaneActivity(this, timerCx);
    });
  }

  render(cx) {
    if (this.details) return renderDetails(this.details, AmpPane, cx);
    if (!checking() && herdrWindow()?.visible && !this.sampler) {
      this.startSampler(cx);
    }
    const paneId = this.paneId || props()?.pane;
    const allPanes = panes();
    const source = allPanes.find((item) => item.pane === paneId);
    const list = terminals();
    const { paneInfo: shown, liveTerm } = paneContext(source, focused(), list, allPanes);
    const paneInfo = checkShell(this, cx, shown, list);
    this.displayedPane = paneInfo;
    if (!paneInfo) { stopPaneQuota(this); return div(); }

    const base = theme();
    const background = paneInfo.program_background;
    const t = base;
    const p = resolveAmpPalette(t, settings(), shared);
    const labels = liveTerm?.labels && typeof liveTerm.labels === "object" ? liveTerm.labels : {};

    if (!isAgentPane(paneInfo, labels)) {
      stopPaneQuota(this);
      return renderPlainShellHeader(
        this,
        paneId,
        paneInfo,
        allPanes,
        background ? programInk(base, background) : base,
        p,
        background,
      );
    }

    const field = (key) =>
      typeof labels["ork." + key] === "string" ? labels["ork." + key].trim() : "";
    const rawAgentName = field("name");
    const isRemote = isRemoteTerminal(paneInfo) || isRemoteTerminal(liveTerm);
    const runNum = field("run");
    const telemetry = shared("ork.telemetry") || {};
    const sessionKey = field("session");
    const sharedAgent =
      sessionKey && !isRemote ? telemetry?.agentsBySession?.[sessionKey] : null;

    const fullAgentName =
      rawAgentName ||
      sharedAgent?.fullName ||
      (runNum ? `run ${runNum}` : "") ||
      paneInfo.program?.name ||
      "agent";
    const displayName =
      paneInfo.name || shortMartianName(fullAgentName, paneInfo.program?.name || "agent");
    const rawModel = field("model") || sharedAgent?.modelShort || "";
    const rawEffort = shownEffort(field("effort"), sharedAgent) || sharedAgent?.effortLabel || "";
    const identity = parseAgentIdentity(fullAgentName, rawModel, rawEffort);
    const sigColor = t[martianColorKey(fullAgentName)] || t.accent;

    const st = resolvePaneStatus(paneInfo.status, field("state"));
    const rawFocus = field("focus") || sharedAgent?.task || "";
    const repo = repoBasename(paneInfo.cwd);
    const cleanPaneTitle =
      paneInfo.title &&
      paneInfo.title !== paneInfo.terminal &&
      !/^t\d+$/u.test(paneInfo.title) &&
      !/^[^/\s]+@[^:\s]+:/u.test(paneInfo.title)
        ? paneInfo.title.replace(/\s*\|\s*[0-9a-f]{6,}[0-9a-f-….]*$/iu, "").trim()
        : "";
    const task = rawFocus || cleanPaneTitle || repo;
    const width = this.barWidth / (Number(settings().zoom) || 1);
    const available =
      width - (paneInfo.zoomed && width >= 350 ? 94 : 0);
    const model = identity.modelShort;
    const effort = identity.effortLabel || rawEffort;
    const waits = st === "working" && isWaiting(labels);
    const state = waits ? "WAITING" :
      { working: "WORKING", blocked: "NEEDS YOU", done: "DONE", idle: "IDLE" }[st] || (paneInfo.resumed ? "LIVE" : "UNKNOWN");
    const stateColor = st === "blocked" ? t.blocked : waits ? t.accent : t.muted;
    const botTint = st === "blocked" ? t.blocked : paneInfo.focused ? sigColor : t.muted;
    const links = taskLinks(rawFocus).slice(0, width >= 700 ? 2 : Number(width >= 360));
    const harness = field("harness") || paneInfo.program?.key || sharedAgent?.harness || "";
    const reading = readPaneQuota(this, cx, telemetry, paneInfo.terminal, liveTerm, harness, rawModel || model);
    const isShowUsage = width >= 360;
    const showGrooves = available >= 430;
    const repoMaxChars = available >= 760 ? 22 : available >= 620 ? 16 : 12;
    const repoDisplay = middleElide(repo, repoMaxChars);
    const progIcon = renderProgramIcon(paneInfo.program, 11.5, t.dim);
    const lcdInk = paneInfo.focused ? p.lcdInkFocus : p.lcdInkIdle;
    const monoFont = ampMonoFont(settings(), shared);
    const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
    const liveAgent = agents().find((a) => a.address === paneInfo.terminal);
    if (st !== this.lastStatus || this.clockTerminal !== paneInfo.terminal) {
      this.clockTerminal = paneInfo.terminal;
      this.lastStatus = st;
      this.fallbackSince = Date.now();
    }
    const since =
      typeof liveAgent?.since === "number" && liveAgent.since > 0
        ? liveAgent.since
        : this.fallbackSince;
    const clockDisplay = formatClock(Math.max(0, Date.now() - since));
    const visMode = getVisMode(paneId);
    const agentFaceSeed = faceSeed(fullAgentName || displayName);
    const showClock = width >= 250;
    const shaded = isShadedLayout() || this.barHeight <= SHADE_HEIGHT + 8;
    const expanded = !shaded && (isExpandedLayout() || this.barHeight >= FULL_HEIGHT + 16);
    const captionText = taskCaption(task, links);
    if (captionText !== this.tickerTask) {
      this.tickerTask = captionText;
      this.tickerOffset = 0;
      this.tickerPhase = 0;
    }
    const reservedLcdPx =
      VIS_W + (showClock ? 64 : 18) + (isShowUsage ? 158 : 0) + links.length * 76 + 44;
    const taskCharsCap = Math.max(12, Math.floor(Math.max(80, width - reservedLcdPx) / 6.7));
    this.tickerOverflow = !expanded && Boolean(captionText && captionText.length > taskCharsCap);
    const displayTaskText =
      !expanded &&
      this.isTickerHovered &&
      this.tickerOverflow &&
      settings().reduce_motion !== true
        ? tickerSlice(captionText, this.tickerOffset, taskCharsCap)
        : captionText;
    const toggleStatusBay = (_e, clickCx) => {
      clickCx.stop_propagation();
      this.tickerOffset = 0;
      this.tickerPhase = 0;
      toggleStatusExpand(clickCx);
    };

    const ctx = {
      agentFaceSeed,
      allPanes,
      available,
      botTint,
      captionText,
      clockDisplay,
      displayName,
      displayTaskText,
      effort,
      etched,
      expanded,
      identity,
      isShowUsage,
      lcdInk,
      links,
      model,
      monoFont,
      p,
      paneId,
      paneInfo,
      progIcon,
      rawAgentName,
      reading,
      repo,
      repoDisplay,
      showClock,
      showGrooves,
      st,
      state,
      stateColor,
      t,
      task,
      toggleStatusBay,
      visMode,
      waits,
      width,
    };

    if (shaded) return renderShadedPaneDeck(this, ctx);
    return renderFullOrExpandedPaneDeck(this, ctx);
  }
}
