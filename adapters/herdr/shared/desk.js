// The plain and AMP desks own the same navigation, selection, drafts and keyboard actions.
import { hasUsageDock } from "./block-visibility.js";
import { View } from "gpui-kit";
import { agents, closeOverlay, exec, hc, home, layout, panes, run, spaces, terminals } from "herdr";
import { deliverAgentMessage, execOrkFor, launchHarnessTab, resolveSelectedRow, runOrkJsonFor } from "./controller.js";
import { agentDirectory, destination, nextPollDelayMs } from "./model.js";

export class AgentDesk extends View {
  initDesk(startProps) {
    this.isBare = startProps.bare === true;
    this.coordination = this.isBare && !startProps.role && !startProps.mode && !startProps.allSpaces;
  }

  pollDelayMs() {
    const gate = this.statusData?.gate;
    const hasActive = Boolean(gate?.quiet || gate?.is_taken || gate?.queue?.length) || this.lastRows.some(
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

  activeSpace() {
    const list = spaces();
    return Array.isArray(list) ? list.find((s) => s.active) || null : null;
  }

  cancelNewAgent() {
    if (this.deskAction) this.navigate("inbox");
    this.showMission = false;
    this.menu = "";
    this.focusHandle.focus();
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
    this.selectedRow = item || null;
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

  changePause(paused, cx) {
    if (this.gateChanging || this.isRefreshing) return;
    this.handoff = null;
    this.gateChanging = true;
    cx.notify();
    cx.spawn(async (asyncCx) => {
      try {
        const result = await execOrkFor(this, exec, home(), ["gate", paused ? "--pause" : "--resume", "--json"]);
        if (result.code !== 0) this.setBanner(result.stderr?.trim() || "Gate change failed", "blocked");
      } catch {
        this.setBanner("Gate change unconfirmed. Check status before continuing.", "blocked");
      } finally {
        this.gateChanging = false;
        if (!this.isDisposed) {
          await this.refreshAll(asyncCx);
          asyncCx.notify();
        }
      }
    });
  }

  handoffVisible() {
    const gate = this.statusData?.gate;
    if (!this.handoff || this.handoff.since_ms !== gate?.handoff_ms) return false;
    if (gate.quiet?.mode !== "paused") return true;
    return this.handoff.paused && this.handoff.sessions.length === gate.quiet.total
      && JSON.stringify(this.handoff.pending) === JSON.stringify(gate.quiet.pending);
  }

  toggleHandoff(cx) {
    if (this.readingHandoff) return;
    if (this.handoffVisible()) {
      this.handoff = null;
      cx.notify();
      return;
    }
    this.readingHandoff = true;
    cx.notify();
    cx.spawn(async (asyncCx) => {
      try {
        this.handoff = await runOrkJsonFor(this, exec, home(), ["gate", "--handoff", "--json"]);
        if (!this.handoff) this.setBanner("Could not read resume points.", "blocked");
      } finally {
        this.readingHandoff = false;
        if (!this.isDisposed) asyncCx.notify();
      }
    });
  }

  navigate(command) {
    if (command === "inbox") this.deskAction = false;
    else if (["new-agent", "peers", "agents"].includes(command) && (this.coordination || this.deskAction)) {
      this.deskAction = true;
      this.selectAgent(null);
      this.statusFilter = "";
      this.agentSearch.set_value("");
      if (command === "agents") command = "peers";
    }
    this.mode = destination(command);
    if (command === "inbox") {
      this.coordination = true;
      this.showMission = false;
      this.menu = "";
      this.editingWallet = null;
      this.selectAgent(null);
      return;
    }
    if (this.mode === "agents") {
      this.coordination = false;
      this.editingWallet = null;
      if (command === "new-agent") {
        this.openNewAgentForm(this.activeSpace());
        return;
      }
      this.showMission = false;
      this.launchId = this.allSpaces ? "" : this.scopeId || this.activeSpace()?.id || "";
      this.menu = "";
    }
    if (command === "peers") {
      this.allSpaces = true;
      this.scopeId = "";
      this.selectAgent(null);
    }
  }

  inspectAgent(row, cx, compose = false) {
    this.navigate("peers");
    this.statusFilter = "";
    this.agentSearch.set_value("");
    const inbox = this.inbox();
    this.lastTerminal = inbox.current;
    const section = inbox.sections.find((part) =>
      (part.visibleItems || part.items).some((item) => item.id === row.id));
    const match = section && (section.visibleItems || section.items).find((item) => item.id === row.id);
    if (match && section.id !== "snoozed") {
      this.selectAgent(match);
      this.composing = compose;
      this.openGroups[section.id] = true;
      if (!this.deskAction) this.revealSelection(this.inbox());
    } else this.setBanner("Session no longer visible. Refresh Coordination.");
    if (this.composing) this.inboxInput.focus();
    else this.focusHandle.focus();
    cx.notify();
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

  canStartWork(cx) {
    if (!this.statusData?.gate?.quiet) return true;
    this.setBanner("This machine is paused. Check Coordination.", "blocked");
    cx.notify();
    return false;
  }

  sendAgentMessage(cx) {
    if (!this.canStartWork(cx)) return;
    const row = resolveSelectedRow(this, this.inbox());
    const text = this.inboxInput.value().trim();
    if (text.length > 2000) {
      this.setBanner("Message exceeds 2,000 characters", "blocked");
      cx.notify();
      return;
    }
    if (!row || !text || this.isSending) return;
    this.isSending = true;
    cx.notify();
    cx.spawn(async (asyncCx) => {
      try {
        const res = await deliverAgentMessage(
          this,
          { hcFn: hc, execFn: exec, homeDir: home(), terminalsFn: terminals },
          row,
          text,
          { mailOnly: this.mailOnly },
        );
        this.setBanner(res.message, res.ok ? "done" : "blocked");
        if (res.ok) {
          if (this.drafts?.get(row.key)?.text.trim() === text) this.drafts.delete(row.key);
          if (this.inboxKey === row.key && this.inboxInput.value().trim() === text) {
            this.inboxInput.set_value("");
            this.composing = false;
            this.focusHandle?.focus();
          }
        }
      } catch {
        this.setBanner(`Couldn't reach ${row.shortName}`, "blocked");
      } finally {
        this.isSending = false;
        asyncCx.notify();
      }
    });
  }

  spawnNewAgent(cx) {
    if (!this.canStartWork(cx)) return;
    const prompt = this.missionInput.value().trim();
    if (prompt.length > 2000) {
      this.setBanner("Prompt exceeds 2,000 characters", "blocked");
      cx.notify();
      return;
    }
    const target = spaces().find((space) => space.id === this.launchId) || null;
    const folder = this.launchDirInput.value().trim() || target?.folder || "";
    if (!folder && !target) return;
    launchHarnessTab(run, {
      spaceId: target?.id || "",
      folder,
      harness: this.launchHarness,
      model: this.launchModelInput.value().trim(),
      effort: this.launchEffort,
      prompt,
    });
    this.setBanner("Started in " + (target?.name || folder), "done");
    this.missionInput.set_value("");
    if (this.deskAction) this.navigate("inbox");
    this.showMission = false;
    this.menu = "";
    this.focusHandle?.focus?.();
    this.refreshSoon(cx);
  }

  handleKeyDown(event, cx) {
    const key = event?.key || "";
    if (
      key === "escape" &&
      this.mode !== "usage" &&
      (this.menu || this.composing || this.moreActions || this.showMission) &&
      !this.editingWallet
    ) {
      cx.stop_propagation();
      if (this.menu) this.menu = "";
      else if (this.moreActions) this.moreActions = false;
      else if (this.composing) this.composing = false;
      else this.cancelNewAgent();
      this.focusHandle.focus();
      cx.notify();
      return;
    }
    const atRoot = this.focusHandle.is_focused();
    const atDrawer = this.drawerFocus?.is_focused();
    if (key === "escape" && !atRoot && (!atDrawer || this.editingWallet)) {
      cx.stop_propagation();
      if (this.mode === "usage") {
        this.editingWallet = null;
        this.drawerFocus.focus();
      } else {
        this.focusHandle.focus();
      }
      cx.notify();
      return;
    }
    if (!atRoot && !atDrawer) return;
    if (key === "4" || (key === "escape" && this.mode === "usage" && !this.editingWallet)) {
      cx.stop_propagation();
      if (hasUsageDock(layout())) run("ork-amp.usage");
      else this.toggleUsage(this.mode !== "usage", cx);
      return;
    }
    if (atDrawer && (key === "enter" || key === "space")) return;
    const shortcut = { 1: "agents", 2: "new-agent", 3: "peers", 5: "inbox" }[key];
    if (shortcut) {
      cx.stop_propagation();
      this.navigate(shortcut);
      this.focusHandle.focus();
      cx.notify();
      return;
    }
    if (key === "r") {
      this.refreshSoon(cx, { forceQuota: this.isUsageOpen() });
      return;
    }
    if (key === "escape") {
      if (this.editingWallet) {
        this.editingWallet = null;
        cx.notify();
      } else if (this.showScreen) {
        this.toggleScreen(cx);
        cx.notify();
      } else if (this.deskAction) {
        this.navigate("inbox");
        cx.notify();
      } else if (this.overlayId) {
        closeOverlay(this.overlayId);
      }
      return;
    }
    if (!this.coordination && !this.deskAction) this.directoryKey(key, cx);
  }

  directoryKey(key, cx) {
    const inbox = this.inbox();
    const rows = inbox.visible;
    if (rows.length === 0) return;
    const currentIdx = this.inboxKey
      ? rows.findIndex((r) => r.key === this.inboxKey)
      : rows.findIndex((r) => r.current);
    if (key === "down" || key === "j") {
      this.selectAgent(rows[(currentIdx + 1) % rows.length]);
      this.revealSelection(inbox);
      cx.notify();
    } else if (key === "up" || key === "k") {
      this.selectAgent(
        rows[(currentIdx === -1 ? rows.length - 1 : currentIdx - 1 + rows.length) % rows.length],
      );
      this.revealSelection(inbox);
      cx.notify();
    } else if (key === "space" && rows[currentIdx]) {
      cx.stop_propagation();
      this.selectAgent(this.inboxKey ? null : rows[currentIdx]);
      cx.notify();
    } else if (key === "enter" && rows[currentIdx]?.terminal) {
      this.focusSession(rows[currentIdx].terminal);
    } else if (key === "p") {
      this.openPeek(rows[currentIdx], cx);
    } else if (key === "s" && rows[currentIdx]?.terminal) {
      if (!this.inboxKey) this.selectAgent(rows[currentIdx]);
      this.toggleScreen(cx);
    }
  }
}
