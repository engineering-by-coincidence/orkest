// Native GPUI Orkest panel mod (`ork`) for Herdr Desktop (`herdr-app`).
// Agents, mailbox, worker runs, and account quotas share a dock or floating view.

import { InputState, ScrollHandle } from "gpui-base";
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
  settings,
  spaces,
  terminals,
} from "herdr";

import {
  buildInboxModel,
  focusSessionForView,
  followFocusForView,
  GROUPS_STORAGE_KEY,
  openPeekForView,
  renderInbox,
  revealSelectionForView,
  toggleGroupForView,
} from "./inbox-view.js";
import {
  handleOrkKeyDown,
  refreshAllForView,
  refreshSelectedScreenForView,
  saveBalanceForView,
  sendAgentMessageForView,
  spawnNewAgentForView,
} from "./ork-actions.js";
import {
  followWorkerRun,
  isOrkPanelShown,
  parseJsonSafe,
  POLL_MS,
  QUOTA_TTL_MS,
} from "./shared/controller.js";
import { cleanText } from "./shared/identity.js";
import { agentDirectory, destination, nextPollDelayMs } from "./shared/model.js";
import { latestBalance } from "./shared/quota.js";
import { DRAWER_MS, renderOrkRoot } from "./ui.js";
import { renderQuota } from "./usage-view.js";

export default class OrkMod extends View {
  init(initialProps, cx) {
    const startProps = initialProps || props() || {};
    this.isBare = startProps.bare === true;
    this.mode = destination(startProps.mode);
    this.reduceMotion = settings().reduce_motion === true;
    this.inspectorHeight = 0;
    this.allSpaces = Boolean(startProps.allSpaces || startProps.mode === "peers");
    this.showMission = false;
    this.mailOnly = false;
    this.inboxKey = "";
    this.openGroups = parseJsonSafe(localStorage.getItem(GROUPS_STORAGE_KEY)) || {};
    this.scopeId = "";
    this.statusFilter = "";
    this.menu = "";
    this.launchId = !this.allSpaces ? this.activeSpace()?.id || "" : "";
    this.launchHarness = "claude-code";
    this.launchEffort = "";
    this.composing = false;

    this.agentSearch = InputState.new({ placeholder: "Search agents…" });
    this.inboxInput = InputState.new({ placeholder: "Message…" });
    this.inboxInput.on("submit", (_event, eventCx) => this.sendAgentMessage(eventCx));
    this.missionInput = InputState.new({ placeholder: "What should the agent do?" });
    this.launchModelInput = InputState.new({ placeholder: "Default model" });
    this.launchDirInput = InputState.new({ placeholder: "/path/to/project" });
    if (this.activeSpace()?.folder) this.launchDirInput.set_value(this.activeSpace().folder);

    this.externalBalances = new Map();
    this.editingWallet = null;
    this.expandedCredit = null;
    this.balanceCurrency = "USD";
    this.balanceInput = InputState.new({ placeholder: "0.00" });
    this.balanceInput.on("submit", (_event, eventCx) => this.saveBalance(eventCx));

    for (const input of [
      this.balanceInput,
      this.agentSearch,
      this.inboxInput,
      this.missionInput,
      this.launchModelInput,
      this.launchDirInput,
    ]) {
      input.on("change", (_ev, eventCx) => eventCx.notify());
      input.on("focus", (_ev, eventCx) => {
        this.focusedInput = input;
        eventCx.notify();
      });
      input.on("blur", (_ev, eventCx) => {
        if (this.focusedInput === input) this.focusedInput = null;
        eventCx.notify();
      });
    }

    this.overlayId = typeof startProps.overlay === "string" ? startProps.overlay : "";
    this.focusHandle = cx.focus_handle();
    this.drawerFocus = cx.focus_handle();
    this.agentScroll = ScrollHandle.new();
    this.deckHeight = 0;
    this.deckWidth = 0;
    this.screenRequest = 0;

    this.lastSpaceId = "";
    this.statusData = null;
    this.peers = [];
    this.quotaRaw = undefined;
    this.quotaAccounts = [];
    this.apiUsage = [];
    this.quotaFetchedAtMs = 0;
    this.quotaPolledAtMs = 0;
    this.quotaUpdatedAt = "";
    this.quotaRetryAt = 0;
    this.showingCache = false;
    this.quotaFailed = false;
    this.quotaActive = 0;
    this.quotaReadSeq = 0;
    this.quotaAppliedSeq = 0;
    this.cacheChecked = 0;
    this.showScreen = false;
    this.screenLines = [];
    this.screenTerminal = "";
    this.screenLoading = false;
    this.bannerText = "";
    this.bannerLevel = "info";
    this.isRefreshing = false;
    this.statusFailed = false;
    this.isFetchingQuota = false;
    this.isSending = false;
    this.lastStatusMap = new Map();
    this.lastBadge = null;
    this.lastTelemetryJson = "";
    this.wasWindowVisible = herdrWindow()?.visible !== false;
    this.wasPanelShown = this.isPanelShown();
    this.isDisposed = false;
    this.pollTimer = null;
    this.pollBackoffStep = 0;
    this.pollChanged = false;
    this.lastActivityKey = "";
    this.lastRows = [];

    if (checking()) return;

    if (!this.reduceMotion && herdrWindow()?.platform === "macos") {
      cx.spawn(async () => {
        try {
          const result = await exec(
            "/usr/bin/defaults",
            ["read", "com.apple.universalaccess", "reduceMotion"],
            { timeout: 1500 },
          );
          this.reduceMotion = /^(1|true|yes)$/iu.test(result.stdout.trim());
        } catch {
          // Host preference unavailable.
        }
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
    this.isDisposed = true;
    this.drawerExit?.cancel();
    this.pollTimer?.cancel?.();
    this.pollTimer = null;
    this.peekTimer?.cancel?.();
    for (const input of [
      this.balanceInput,
      this.agentSearch,
      this.inboxInput,
      this.missionInput,
      this.launchModelInput,
      this.launchDirInput,
    ]) {
      input?.release?.();
    }
    this.focusHandle?.release?.();
    this.drawerFocus?.release?.();
    this.agentScroll.release();
  }

  isPanelShown() {
    return isOrkPanelShown({
      isBare: this.isBare,
      overlayId: this.overlayId,
      root: layout(),
      panesList: panes(),
      spacesList: spaces(),
      windowInfo: herdrWindow(),
    });
  }

  isUsageOpen() {
    return this.mode === "usage" && this.isPanelShown();
  }

  onWindowShown(cx) {
    if (!checking()) this.refreshSoon(cx);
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
    return refreshAllForView(this, cx, opts);
  }

  walletReading(id) {
    const local = parseJsonSafe(localStorage.getItem(`ork.balance.${id}`));
    const reading = latestBalance(local, this.externalBalances.get(id));
    return reading?.amount == null ? null : reading;
  }

  saveBalance(cx) {
    saveBalanceForView(this, cx);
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

  async applyCommand(command, asyncCx) {
    if (command === "focus") {
      this.focusHandle?.focus?.();
      return;
    }
    if (["agents", "inbox", "peers", "usage", "quota"].includes(command)) {
      this.navigate(command);
      this.focusHandle?.focus?.();
      asyncCx.notify();
      this.pollBackoffStep = 0;
      this.pollChanged = false;
      await this.refreshAll(asyncCx);
      return;
    }
    if (command === "window") {
      this.openFloatingDesk();
      return;
    }
    if (command === "refresh") {
      this.pollBackoffStep = 0;
      this.pollChanged = false;
      await this.refreshAll(asyncCx, { forceQuota: this.isUsageOpen() });
    }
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
    focusSessionForView(this, terminal);
  }

  setBanner(text, level = "info") {
    this.bannerText = cleanText(text, 240);
    this.bannerLevel = level;
  }

  openFloatingDesk() {
    openOverlay({
      mod: "ork",
      kind: "window",
      key: "ork-desk",
      keep: true,
      width: 480,
      height: 640,
      props: { mode: this.mode, allSpaces: this.allSpaces },
    });
  }

  openPeek(row, cx) {
    openPeekForView(this, row, cx);
  }

  followRun(row) {
    if (row?.machine || row?.terminal?.includes("/")) {
      this.focusSession(row.terminal);
      return;
    }
    const fallbackFolder = this.activeSpace()?.folder || "";
    if (!followWorkerRun(this, { runFn: run, homeDir: home() }, row, fallbackFolder)) {
      this.setBanner("Run number unavailable", "blocked");
    }
  }

  toggleScreen(cx) {
    this.showScreen = !this.showScreen;
    this.screenRequest++;
    this.screenLoading = false;
    this.screenTerminal = "";
    this.screenLines = [];
    this.screenError = false;
    if (this.showScreen) cx.spawn(async (asyncCx) => refreshSelectedScreenForView(this, asyncCx));
    cx.notify();
  }

  sendAgentMessage(cx) {
    sendAgentMessageForView(this, cx);
  }

  spawnNewAgent(cx) {
    spawnNewAgentForView(this, cx);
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

  inbox() {
    return buildInboxModel(this);
  }

  inboxSelection(inbox) {
    return inbox.visible.find((item) => item.key === this.inboxKey);
  }

  toggleGroup(section, cx) {
    toggleGroupForView(this, section, cx);
  }

  chooseScope(id, cx) {
    this.scopeId = id === "all" ? "" : id;
    this.allSpaces = id === "all";
    this.menu = "";
    this.selectAgent(null);
    cx.notify();
  }

  followFocus(inbox) {
    followFocusForView(this, inbox);
  }

  revealSelection(inbox, key = this.inboxKey) {
    revealSelectionForView(this, inbox, key);
  }

  handleKeyDown(event, cx) {
    handleOrkKeyDown(this, event, cx);
  }

  render(cx) {
    return renderOrkRoot(this, cx, renderInbox, renderQuota);
  }
}
