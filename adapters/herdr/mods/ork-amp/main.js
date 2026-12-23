// Winamp-styled GPUI panel & bottom usage-dock mod (`ork-amp`) for Herdr Desktop (`layouts/ork-amp.json`).

import { View } from "gpui-kit";
import {
  agents,
  checking,
  exec,
  focused,
  window as herdrWindow,
  home,
  layout,
  nextCommand,
  openOverlay,
  panes,
  props,
  run,
  setShared,
  shared,
  spaces,
  terminals,
  theme,
} from "herdr";

import {
  applyAmpCommand,
  handleAmpKeyDown,
  refreshAllForAmpView,
  refreshSelectedScreenForAmpView,
  saveBalanceForView,
  sendAmpAgentMessage,
  spawnAmpNewAgent,
} from "./amp-actions.js";
import { initAmpViewState, releaseAmpViewState, renderAmpDeskPanel } from "./amp-desk.js";
import { renderUsageDock, toggleUsageDockForView } from "./amp-dock.js";
import { buildAmpInboxModel } from "./amp-inbox.js";
import {
  ampTokens,
  DRAWER_MS,
  FOLDED_HELPERS_KEY,
  GROUPS_STORAGE_KEY,
} from "./amp-widgets.js";
import { AMP_USAGE_DOCK_KEY, AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";
import {
  followWorkerRun,
  isOrkPanelShown,
  POLL_MS,
  QUOTA_TTL_MS,
  walletReadingFor,
} from "./shared/controller.js";
import { cleanText, isRemoteTerminal } from "./shared/identity.js";
import {
  agentDirectory,
  destination,
  nextPollDelayMs,
} from "./shared/model.js";

export default class OrkAmpMod extends View {
  init(initialProps, cx) {
    const startProps = initialProps || props() || {};
    initAmpViewState(this, startProps, cx);

    if (checking()) return;
    if (this.isUsageDock) setShared(AMP_USAGE_DOCK_KEY, true);

    if (!this.reduceMotion && herdrWindow()?.platform === "macos") {
      cx.spawn(async () => {
        try {
          const result = await exec(
            "/usr/bin/defaults",
            ["read", "com.apple.universalaccess", "reduceMotion"],
            { timeout: 1500 },
          );
          this.reduceMotion = /^(1|true|yes)$/iu.test(result.stdout.trim());
        } catch {}
      });
    }
    this.startCommandLoop(cx);
    /* eslint-disable-next-line unicorn/no-array-method-this-argument -- GPUI Timer.every(ms, callback). */
    this.pollTimer = cx.timer.every(POLL_MS, (timerCx) => {
      if (this.isDisposed || herdrWindow()?.visible === false || Date.now() + 250 < this.nextPollAt)
        return;
      timerCx.spawn(async (asyncCx) => this.refreshAll(asyncCx));
    });
    cx.spawn(async (asyncCx) => this.refreshAll(asyncCx));
  }

  close() {
    releaseAmpViewState(this);
  }

  isPanelShown() {
    return isOrkPanelShown({
      modName: "ork-amp",
      blockId: this.isUsageDock ? "usage-dock" : "",
      isBare: this.isBare,
      overlayId: this.overlayId,
      root: layout(),
      panesList: panes(),
      spacesList: spaces(),
      windowInfo: herdrWindow(),
    });
  }

  isUsageDrawerOpen() {
    if (!this.isPanelShown()) return false;
    if (this.isUsageDock) {
      return Boolean(shared(AMP_USAGE_DOCK_OPEN_KEY)) || this.deckHeight >= 90;
    }
    if (Boolean(shared(AMP_USAGE_DOCK_KEY)) && !this.overlayId) return false;
    return this.mode === "usage";
  }

  isUsageOpen() {
    if (!this.isPanelShown()) return false;
    if (this.isUsageDock) return true;
    return this.isUsageDrawerOpen();
  }

  onPanelShown(cx) {
    if (checking() || !this.isUsageOpen()) return;
    const now = Date.now();
    if (!this.quotaPolledAtMs || this.quotaFailed || now - this.quotaPolledAtMs >= QUOTA_TTL_MS) {
      this.refreshSoon(cx);
    }
  }

  pollDelayMs() {
    const hasActive = this.lastRows.some(
      (row) => row.status === "working" || row.status === "blocked",
    );
    return nextPollDelayMs({
      mode: this.isUsageOpen() ? "usage" : "agents",
      hasActive,
      hasFailure: Boolean(this.statusFailed && !this.statusData),
      changed: this.pollChanged,
      idleStep: this.pollBackoffStep,
    });
  }

  refreshSoon(cx, { forceQuota = false } = {}) {
    this.pollBackoffStep = 0;
    this.pollChanged = false;
    cx.spawn(async (asyncCx) => this.refreshAll(asyncCx, { forceQuota }));
  }

  refreshAll(cx, opts) {
    return refreshAllForAmpView(this, cx, opts);
  }

  walletReading(id) {
    return walletReadingFor(this, id);
  }

  saveBalance(cx) {
    saveBalanceForView(this, cx);
  }

  applyCommand(command, asyncCx) {
    return applyAmpCommand(this, command, asyncCx);
  }

  startCommandLoop(cx) {
    cx.spawn(async (asyncCx) => {
      while (!this.isDisposed) {
        const command = await nextCommand();
        if (this.isDisposed) return;
        await this.applyCommand(command, asyncCx);
        asyncCx.notify();
      }
    });
  }

  toggleUsageDock(open, cx) {
    toggleUsageDockForView(this, open, cx);
  }

  activeSpace() {
    const list = spaces();
    return Array.isArray(list) ? list.find((s) => s.active) || null : null;
  }

  openNewAgentForm(scope) {
    const target = scope || this.activeSpace();
    this.launchId = target?.id || "";
    if (target?.folder && !this.launchDirInput.value().trim()) {
      this.launchDirInput.set_value(target.folder);
    }
    this.showMission = true;
    this.menu = "";
  }

  selectAgent(item) {
    const drafts = (this.drafts ??= new Map());
    if (this.inboxKey) {
      const text = this.inboxInput.value();
      if (text) drafts.set(this.inboxKey, { text, mailOnly: this.mailOnly });
      else drafts.delete(this.inboxKey);
    }
    this.inspectorHeight = 0;
    this.inboxKey = item?.key || "";
    const draft = drafts.get(this.inboxKey);
    this.moreActions = false;
    this.composing = false;
    this.screenRequest++;
    this.screenLoading = false;
    this.screenError = false;
    this.inboxInput.set_value(draft?.text || "");
    this.mailOnly = Boolean(draft?.mailOnly);
    this.showScreen = false;
    this.screenLines = [];
    this.screenTerminal = "";
  }

  navigate(command) {
    this.mode = destination(command);
    if (this.mode === "agents") {
      this.editingWallet = null;
      if (command === "new-agent") {
        this.openNewAgentForm(this.activeSpace());
        return;
      }
      this.showMission = false;
      this.launchId = this.allSpaces ? "" : this.scopeId || this.activeSpace()?.id || "";
      this.menu = "";
    }
    if (["peers", "inbox"].includes(command)) {
      this.allSpaces = true;
      this.scopeId = "";
      this.selectAgent(null);
    }
  }

  directory(isGlobal = false) {
    const space =
      !isGlobal && this.scopeId
        ? spaces().find((item) => item.id === this.scopeId)
        : this.activeSpace();
    if (!isGlobal && this.scopeId && !space) return { rows: [] };
    if (!isGlobal && space?.id !== this.lastSpaceId) {
      if (this.lastSpaceId && !this.allSpaces) this.selectAgent(null);
      this.lastSpaceId = space?.id;
    }
    return agentDirectory({
      space,
      allSpaces: isGlobal || this.allSpaces,
      terminals: terminals(),
      panes: panes(),
      agents: agents(),
      peers: this.peers,
    });
  }

  focusSession(terminal) {
    if (!terminal) {
      this.setBanner("This agent has no linked Herdr terminal.");
      return;
    }
    this.bannerText = "";
    const matches = panes().filter((candidate) => candidate.terminal === terminal);
    const pane =
      matches.find((item) => item.focused) ||
      matches.find((item) => item.tab === focused()?.tab) ||
      matches[0];
    if (pane) run("pane.focus", { pane: pane.pane });
    else run("agent.focus", { terminal });
  }

  followRun(row) {
    if (isRemoteTerminal(row)) {
      this.focusSession(row.terminal);
      return;
    }
    const fallbackFolder = this.activeSpace()?.folder || "";
    if (!followWorkerRun(this, { runFn: run, homeDir: home() }, row, fallbackFolder)) {
      this.setBanner("Run number unavailable", "blocked");
    }
  }

  setBanner(text, level = "info") {
    this.bannerText = cleanText(text, 240);
    this.bannerLevel = level;
  }

  openFloatingDesk() {
    openOverlay({
      mod: "ork-amp",
      kind: "window",
      key: "ork-amp-desk",
      keep: true,
      width: 480,
      height: 640,
      props: { mode: this.mode, allSpaces: this.allSpaces },
    });
  }

  openPeek(row, cx) {
    if (!row?.terminal || this.peekTerminal) return;
    this.peekTerminal = row.terminal;
    cx.notify();
    const clear = (context) => {
      this.peekTerminal = "";
      if (!this.isDisposed) context.notify();
    };
    try {
      run("terminal.peek", { terminal: row.terminal });
      this.peekTimer = cx.timer.after(4000, clear);
    } catch {
      this.setBanner("Couldn’t open the terminal preview.", "blocked");
      clear(cx);
    }
  }

  toggleScreen(cx) {
    this.showScreen = !this.showScreen;
    this.screenRequest++;
    this.screenLoading = false;
    this.screenTerminal = "";
    this.screenLines = [];
    this.screenError = false;
    if (this.showScreen) cx.spawn(async (asyncCx) => refreshSelectedScreenForAmpView(this, asyncCx));
    cx.notify();
  }

  sendAgentMessage(cx) {
    sendAmpAgentMessage(this, cx);
  }

  spawnNewAgent(cx) {
    spawnAmpNewAgent(this, cx);
  }

  toggleUsage(open, cx) {
    this.drawerExit?.cancel();
    this.drawerExit = null;
    if (!open && !this.reduceMotion && cx.timer) {
      this.drawerExit = cx.timer.after(DRAWER_MS + 20, (endCx) => {
        this.drawerExit = null;
        endCx.notify();
      });
    }
    this.mode = open ? "usage" : "agents";
    if (open) this.nextPollAt = 0;
    if (!open) this.editingWallet = null;
    this.drawerFocus.focus();
    cx.notify();
    const now = Date.now();
    if (
      open &&
      this.isPanelShown() &&
      (!this.quotaPolledAtMs || this.quotaFailed || now - this.quotaPolledAtMs >= QUOTA_TTL_MS)
    ) {
      this.refreshSoon(cx);
    }
  }

  toggleHelpers(parentId, cx) {
    if (!parentId) return;
    if (this.foldedHelpers.has(parentId)) this.foldedHelpers.delete(parentId);
    else this.foldedHelpers.add(parentId);
    localStorage.setItem(FOLDED_HELPERS_KEY, JSON.stringify([...this.foldedHelpers]));
    cx.notify();
  }

  inbox() {
    return buildAmpInboxModel(this);
  }

  followFocus(inbox) {
    const previous = this.lastTerminal;
    this.lastTerminal = inbox.current;
    if (
      !inbox.current ||
      previous === inbox.current ||
      this.composing ||
      this.showScreen ||
      this.moreActions ||
      this.inboxInput.value()
    ) {
      return;
    }
    const active = inbox.visible.find((row) => row.current);
    if (previous === undefined && active && !this.inboxKey) this.selectAgent(active);
    if (this.inboxKey && this.inboxKey !== active?.key) this.selectAgent(active);
    if (active && previous !== undefined) this.revealSelection(inbox, active.key);
  }

  inboxSelection(inbox) {
    return inbox.visible.find((item) => item.key === this.inboxKey);
  }

  toggleGroup(section, cx) {
    const prevTimer = this.sectionClosing.get(section.id);
    if (prevTimer) {
      prevTimer.cancel?.();
      this.sectionClosing.delete(section.id);
    }
    if (section.open && !this.reduceMotion && cx?.timer) {
      const motion = ampTokens().motion;
      const timer = cx.timer.after(motion.normal + 25, (endCx) => {
        this.sectionClosing.delete(section.id);
        endCx.notify();
      });
      this.sectionClosing.set(section.id, timer);
    }
    this.openGroups[section.id] = !section.open;
    const sectionRows = section.visibleItems || section.items;
    if (section.open && sectionRows.some((item) => item.key === this.inboxKey)) {
      this.selectAgent(null);
    }
    localStorage.setItem(GROUPS_STORAGE_KEY, JSON.stringify(this.openGroups));
    cx.notify();
  }

  chooseScope(id, cx) {
    this.scopeId = id === "all" ? "" : id;
    this.allSpaces = id === "all";
    this.menu = "";
    this.selectAgent(null);
    cx.notify();
  }

  revealSelection(inbox, key = this.inboxKey) {
    let index = 0;
    for (const section of inbox.sections) {
      index++;
      if (!section.open && !this.sectionClosing.has(section.id)) continue;
      const list = section.visibleItems || section.items;
      const offset = list.findIndex((item) => item.key === key);
      if (offset !== -1) {
        this.agentScroll.scroll_to_item(index + offset);
        return;
      }
      index += list.length;
    }
  }

  handleKeyDown(event, cx) {
    handleAmpKeyDown(this, event, cx);
  }

  render(cx) {
    const isWindowVisible = herdrWindow()?.visible !== false;
    if (!checking() && isWindowVisible && !this.wasWindowVisible) this.refreshSoon(cx);
    this.wasWindowVisible = isWindowVisible;
    const panelShown = this.isPanelShown();
    if (!checking() && panelShown && !this.wasPanelShown) this.onPanelShown(cx);
    this.wasPanelShown = panelShown;

    if (this.peekTerminal && focused()?.terminal === this.peekTerminal && !focused()?.pane) {
      this.peekTimer?.cancel?.();
      this.peekTerminal = "";
    }
    const t = theme();
    if (this.isUsageDock) return renderUsageDock(this, t);
    return renderAmpDeskPanel(this, t);
  }
}
