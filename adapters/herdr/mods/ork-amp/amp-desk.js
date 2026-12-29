// Main right-hand / floating Winamp desk shell renderer and state lifecycle helpers for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, InputState, ScrollHandle, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { checking, window as herdrWindow, setShared, settings, shared } from "herdr";

import { renderInbox } from "./amp-inbox.js";
import { renderQuota } from "./amp-usage.js";
import { renderUsageToggle } from "./amp-wallets.js";
import {
  ampPal,
  ampTokens,
  control,
  renderQuietButton,
  drawer,
  FOLDED_HELPERS_KEY,
  GROUPS_STORAGE_KEY,
  GUTTER,
  iconButton,
  monoFontFamily,
  renderHeader,
  TYPE,
} from "./amp-widgets.js";
import { AMP_USAGE_DOCK_KEY } from "./shared/amp-palette.js";
import { coordinationBar, renderCoordination } from "./shared/coordination.js";
import { parseJsonSafe } from "./shared/controller.js";
import { destination, summarizeCounts } from "./shared/model.js";

export function initAmpViewState(view, startProps, cx) {
  view.initDesk(startProps);
  view.isUsageDock = startProps.role === "usage-dock";
  view.dockAnimTimer = null;
  view.dockAnimPx = null;
  view.dockAnimating = false;
  view.sectionClosing = new Map();
  view.foldedHelpers = new Set(parseJsonSafe(localStorage.getItem(FOLDED_HELPERS_KEY)) || []);
  view.menuHeight = 0;
  view.menuClosing = null;
  view.mode = view.isUsageDock ? "usage" : destination(startProps.mode);
  view.reduceMotion = settings().reduce_motion === true;
  view.inspectorHeight = 0;
  view.allSpaces = Boolean(startProps.allSpaces || startProps.mode === "peers");
  view.showMission = false;
  view.mailOnly = false;
  view.inboxKey = "";
  view.openGroups = parseJsonSafe(localStorage.getItem(GROUPS_STORAGE_KEY)) || {};
  view.scopeId = "";
  view.statusFilter = "";
  view.menu = "";
  view.launchId = !view.allSpaces ? view.activeSpace()?.id || "" : "";
  view.launchHarness = "claude-code";
  view.launchEffort = "";
  view.composing = false;

  view.agentSearch = InputState.new({ placeholder: "Search…" });
  view.inboxInput = InputState.new({ placeholder: "Message…" });
  view.inboxInput.on("submit", (_event, eventCx) => view.sendAgentMessage(eventCx));
  view.missionInput = InputState.new({ placeholder: "What should the agent do?" });
  view.launchModelInput = InputState.new({ placeholder: "Default model" });
  view.launchDirInput = InputState.new({ placeholder: "/path/to/project" });
  if (view.activeSpace()?.folder) view.launchDirInput.set_value(view.activeSpace().folder);

  view.externalBalances = new Map();
  view.editingWallet = null;
  view.expandedCredit = null;
  view.balanceCurrency = "USD";
  view.balanceInput = InputState.new({ placeholder: "0.00" });
  view.balanceInput.on("submit", (_event, eventCx) => view.saveBalance(eventCx));

  for (const input of [
    view.balanceInput,
    view.missionInput,
    view.inboxInput,
    view.agentSearch,
    view.launchModelInput,
    view.launchDirInput,
  ]) {
    input.on("change", (_ev, eventCx) => eventCx.notify());
    input.on("focus", (_event, eventCx) => {
      view.focusedInput = input;
      eventCx.notify();
    });
    input.on("blur", (_event, eventCx) => {
      if (view.focusedInput === input) view.focusedInput = null;
      eventCx.notify();
    });
  }

  view.overlayId = typeof startProps.overlay === "string" ? startProps.overlay : "";
  view.focusHandle = cx.focus_handle();
  view.drawerFocus = cx.focus_handle();
  view.usageColHandles = Array.from({ length: 6 }, () => cx.focus_handle());
  view.hoveredUsageCol = "";
  view.agentScroll = ScrollHandle.new();
  view.deckHeight = 0;
  view.deckWidth = 0;
  view.screenRequest = 0;

  view.lastSpaceId = "";
  view.statusData = null;
  view.peers = [];
  view.quotaRaw = undefined;
  view.quotaAccounts = [];
  view.apiUsage = [];
  view.quotaFetchedAtMs = 0;
  view.quotaPolledAtMs = 0;
  view.quotaUpdatedAt = "";
  view.showingCache = false;
  view.quotaFailed = false;
  view.quotaRetryAt = 0;
  view.quotaActive = 0;
  view.quotaReadSeq = 0;
  view.quotaAppliedSeq = 0;
  view.cacheChecked = 0;
  view.showScreen = false;
  view.screenLines = [];
  view.screenTerminal = "";
  view.screenLoading = false;
  view.bannerText = "";
  view.bannerLevel = "info";
  view.isRefreshing = false;
  view.statusFailed = false;
  view.isFetchingQuota = false;
  view.isSending = false;
  view.lastStatusMap = new Map();
  view.lastBadge = null;
  view.lastTelemetryJson = "";
  view.wasWindowVisible = herdrWindow()?.visible !== false;
  view.wasPanelShown = view.isPanelShown();
  view.isDisposed = false;
  view.pollTimer = null;
  view.pollBackoffStep = 0;
  view.pollChanged = false;
  view.lastActivityKey = "";
  view.lastRows = [];
}

export function releaseAmpViewState(view) {
  view.isDisposed = true;
  if (view.isUsageDock && !checking()) setShared(AMP_USAGE_DOCK_KEY, false);
  view.drawerExit?.cancel();
  view.dockAnimTimer?.cancel?.();
  view.dockAnimTimer = null;
  view.menuClosing?.cancel?.();
  view.menuClosing = null;
  if (view.sectionClosing) {
    for (const timer of view.sectionClosing.values()) timer?.cancel?.();
    view.sectionClosing.clear();
  }
  view.pollTimer?.cancel?.();
  view.pollTimer = null;
  view.peekTimer?.cancel?.();
  for (const input of [
    view.agentSearch,
    view.inboxInput,
    view.missionInput,
    view.launchModelInput,
    view.launchDirInput,
    view.balanceInput,
  ]) {
    input?.release?.();
  }
  view.focusHandle?.release?.();
  view.drawerFocus?.release?.();
  if (Array.isArray(view.usageColHandles)) {
    for (const handle of view.usageColHandles) handle?.release?.();
    view.usageColHandles = [];
  }
  view.agentScroll.release();
}

export function renderAmpDeskPanel(view, t) {
  const showSidebarUsage = !Boolean(shared(AMP_USAGE_DOCK_KEY)) || Boolean(view.overlayId);
  if (!showSidebarUsage && view.mode === "usage") view.mode = "agents";

  const p = ampPal(t);
  const tk = ampTokens();
  const controls = { control, iconButton, GUTTER, renderQuietButton, p, tk,
    TYPE: { title: tk.type.heading, body: tk.type.item, meta: tk.agentRow.metaSize } };
  const inbox = view.coordination ? null : view.inbox();
  if (inbox && !view.deskAction) view.followFocus(inbox);
  const selected = inbox && view.inboxSelection(inbox);
  const drawerHeight = Math.round(view.deckHeight * (selected ? 0.5 : 0.6));
  return v_flex().id("ork-amp").size_full().min_h(0).overflow_hidden()
    .bg(view.isBare ? t.chrome : t.surface).font_family(monoFontFamily())
    .text_color(t.foreground).text_size(TYPE.body).track_focus(view.focusHandle).tab_stop(true)
    .focus((style) => style.border_1().border_color(t.accent))
    .on_key_down((ev, keyCx) => view.handleKeyDown(ev, keyCx))
    .when(view.isBare || view.coordination || view.deskAction, (el) => el.child(coordinationBar(view, t, controls)))
    .when(Boolean(inbox) && !view.deskAction, (el) => el.child(renderHeader(view, t, summarizeCounts(inbox.rows))))
    .when(view.statusFailed && !view.coordination, (el) =>
      el.child(
        div().px(GUTTER).pb(4).text_size(TYPE.meta).text_color(t.blocked)
          .child("Couldn’t refresh Orkest · session data may be stale"),
      ),
    ).when(Boolean(view.peekTerminal && selected?.terminal !== view.peekTerminal), (el) =>
      el.child(
        div().px(GUTTER).pb(4).text_size(TYPE.meta).text_color(t.muted)
          .child("Opening live preview…"),
      ),
    ).child(
      view.bannerText
        ? h_flex().w_full().items_center().justify_between().gap(6).px(GUTTER).py("5px")
            .bg(t.raised).border_b_1().border_color(t.border).child(
              div().flex_1().min_w(0).max_h(48).overflow_hidden().whitespace_normal()
                .line_height("16px").text_size(TYPE.meta)
                .text_color(view.bannerLevel === "blocked" ? t.blocked : t.muted)
                .tooltip(view.bannerText).child(view.bannerText),
            ).child(
              iconButton(
                "banner-dismiss",
                "workspace-chrome/x",
                "Dismiss",
                t,
                (_e, dismissCx) => {
                  view.bannerText = "";
                  dismissCx.notify();
                },
              ).self_start(),
            )
        : div(),
    ).child(
      v_flex().id("desk-body").w_full().flex_1().min_h(0).overflow_hidden()
        .on_size_change(({ height, width }, sizeCx) => {
          const zoom = Number(settings().zoom) || 1;
          const nextH = Math.floor(height / zoom);
          const nextW = Math.floor(width / zoom);
          if (nextH === view.deckHeight && nextW === view.deckWidth) return;
          view.deckHeight = nextH;
          view.deckWidth = nextW;
          sizeCx.notify();
        })
        .child(v_flex().flex_1().min_h(0).overflow_hidden().child(
          inbox ? renderInbox(view, t, inbox) : renderCoordination(view, t, controls),
        ))
        .when(showSidebarUsage, (el) =>
          el.child(
            drawer(view, "usage-drawer", view.mode === "usage" ? drawerHeight : 0).bg(t.surface)
              .when(view.mode === "usage" || Boolean(view.drawerExit), (drawerEl) =>
                drawerEl.child(
                  v_flex().w_full().flex_none().h(drawerHeight).border_t_1()
                    .border_color(p.rowBevelDark)
                    .child(div().w_full().h(1).flex_none().bg(p.sheenIdle))
                    .child(renderQuota(view, t)),
                ),
              ),
          ),
        ),
    ).when(showSidebarUsage, (el) => el.child(renderUsageToggle(view, t)));
}
