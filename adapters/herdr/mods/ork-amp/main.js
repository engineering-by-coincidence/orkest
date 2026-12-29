// Winamp-styled GPUI panel & bottom usage-dock mod (`ork-amp`) for Herdr Desktop (`layouts/ork-amp.json`).

import { AgentDesk } from "./shared/desk.js";
import {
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
  theme,
} from "herdr";

import {
  applyAmpCommand,
  refreshAllForAmpView,
  refreshSelectedScreenForAmpView,
  saveBalanceForView,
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
  refreshWhenShown,
  QUOTA_TTL_MS,
  walletReadingFor,
} from "./shared/controller.js";
import { cleanText } from "./shared/identity.js";

export default class OrkAmpMod extends AgentDesk {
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

  render(cx) {
    if (!checking()) refreshWhenShown(this, cx, herdrWindow()?.visible !== false);

    if (this.peekTerminal && focused()?.terminal === this.peekTerminal && !focused()?.pane) {
      this.peekTimer?.cancel?.();
      this.peekTerminal = "";
    }
    const t = theme();
    if (this.isUsageDock) return renderUsageDock(this, t);
    return renderAmpDeskPanel(this, t);
  }
}
