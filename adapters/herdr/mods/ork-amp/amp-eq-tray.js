// Collapsed 6-column static EQ quota tray and usage drawer toggle bar for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, Toggle, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import {
  ampPal,
  ampTokens,
  etched,
  GUTTER,
  renderDisclosureChevron,
} from "./amp-widgets.js";
import { ampBrushedBg, ampGrooves } from "./shared/amp-ui.js";
import { canonicalHarness, formatResetCountdown } from "./shared/identity.js";

const PCT_PROVIDERS = new Set(["claude", "claude-code", "codex", "antigravity", "agy"]);

export function globalUsageColumns(view) {
  const cols = [];
  const representedAccounts = new Set();
  const accounts = Array.isArray(view.quotaAccounts) ? view.quotaAccounts : [];

  for (const acc of accounts) {
    if (!acc || acc.isCredits) continue;
    const provKey = canonicalHarness(acc.harness || acc.provider || acc.accountId || "");
    representedAccounts.add(acc.accountId);
    const short = (acc.shortCode || acc.label?.slice(0, 2) || "??").toUpperCase();
    const accountName = acc.label || acc.accountId || short;

    const candidates = [];
    if (typeof acc.fiveHour === "number" && Number.isFinite(acc.fiveHour)) {
      candidates.push({
        windowLabel: "5H",
        pct: acc.fiveHour,
        reset: acc.fiveReset || (acc.fiveResetAt ? formatResetCountdown(acc.fiveResetAt) : ""),
      });
    }
    if (typeof acc.weekly === "number" && Number.isFinite(acc.weekly)) {
      candidates.push({
        windowLabel: "7D",
        pct: acc.weekly,
        reset: acc.weekReset || (acc.weekResetAt ? formatResetCountdown(acc.weekResetAt) : ""),
      });
    }
    if (candidates.length === 0 && Array.isArray(acc.otherWindows) && acc.otherWindows.length > 0) {
      const first = acc.otherWindows[0];
      if (typeof first?.percent === "number" && Number.isFinite(first.percent)) {
        candidates.push({
          windowLabel: String(first.windowLabel || "WIN").toUpperCase().slice(0, 3),
          pct: first.percent,
          reset: first.reset || "",
        });
      }
    }

    if (acc.unavailable || candidates.length === 0) {
      if (!PCT_PROVIDERS.has(provKey) && !acc.stale) continue;
      const reason = acc.stale ? "Stale" : "Unavailable";
      cols.push({
        id: acc.id || acc.accountId,
        short,
        account: accountName,
        windowLabel: acc.stale ? "STALE" : "N/A",
        pct: null,
        reset: "",
        stale: Boolean(acc.stale),
        unavailable: true,
        detail: `${accountName} · ${reason}`,
      });
      continue;
    }

    candidates.sort((a, b) => a.pct - b.pct);
    const chosen = candidates[0];
    const resetPart = chosen.reset ? `Resets ${chosen.reset}` : "Reset time unavailable";
    const stalePart = acc.stale ? ` · ${acc.stale}` : "";
    cols.push({
      id: `${acc.id || acc.accountId}:${chosen.windowLabel}`,
      short,
      account: accountName,
      windowLabel: chosen.windowLabel,
      pct: Math.max(0, Math.min(100, Math.round(chosen.pct))),
      reset: chosen.reset,
      stale: Boolean(acc.stale),
      unavailable: false,
      detail: `${accountName} · ${chosen.windowLabel} · ${Math.round(chosen.pct)}% left · ${resetPart}${stalePart}`,
    });
  }

  const rawAccounts = Array.isArray(view.quotaRaw?.accounts) ? view.quotaRaw.accounts : [];
  for (const acc of rawAccounts) {
    const prov = canonicalHarness(acc?.harness || "");
    const accKey = acc?.account || acc?.name || prov;
    if (!PCT_PROVIDERS.has(prov) || !accKey || representedAccounts.has(accKey)) continue;
    representedAccounts.add(accKey);
    const shortMap = { "claude-code": "CL", codex: "CO", antigravity: "AG" };
    const short = (shortMap[prov] || String(acc.name || accKey).slice(0, 2)).toUpperCase();
    const accountName = acc.name || accKey;
    const reason = acc.problem ? "Unavailable" : "No quota window";
    cols.push({
      id: `raw-${accKey}`,
      short,
      account: accountName,
      windowLabel: "N/A",
      pct: null,
      reset: "",
      stale: false,
      unavailable: true,
      detail: `${accountName} · ${reason}`,
    });
  }

  return cols;
}

export function renderUsageToggle(view, t) {
  const p = ampPal(t);
  const isOpen = view.mode === "usage";
  const cols = globalUsageColumns(view);
  const liveCount = cols.filter((c) => !c.unavailable).length;
  const isNarrow = view.deckWidth > 0 && view.deckWidth < 330;
  const USAGE_TOGGLE_HEIGHT = ampTokens().header.usageBarHeight;

  let inspected = null;
  const colHandles = isOpen
    ? []
    : cols.slice(0, 6).map((col, idx) => {
        const handle = view.usageColHandles?.[idx] ?? null;
        if (!inspected && (view.hoveredUsageCol === col.id || handle?.is_focused?.())) {
          inspected = col;
        }
        return { col, handle };
      });

  let statusText = "";
  let statusColor = t.dim;
  if (view.isFetchingQuota && liveCount === 0) {
    statusText = "UPDATING…";
    statusColor = t.working;
  } else if (view.quotaFailed && liveCount === 0) {
    statusText = "UNAVAILABLE";
    statusColor = t.blocked;
  } else if (view.quotaRaw === undefined && cols.length === 0) {
    statusText = "LOADING…";
    statusColor = t.dim;
  } else if (cols.length === 0) {
    statusText = "NO DATA";
    statusColor = t.dim;
  } else if (liveCount < cols.length) {
    statusText = `${liveCount}/${cols.length} LIVE`;
    statusColor = t.accent;
  } else {
    statusText = `${liveCount} LIVE`;
    statusColor = p.lcdPhosphor;
  }

  const summaryA11y =
    cols.length > 0
      ? "Open Usage · " + cols.map((c) => c.detail).join("; ")
      : "Open Usage · " + statusText;

  let eqTray = null;
  if (!isOpen) {
    const eqWell =
      cols.length === 0
        ? h_flex().id("usage-eq-empty").w_full().h(30).px(8).items_center().justify_between()
            .rounded(2).bg(p.lcdBg).border_t_1().border_l_1().border_color(p.lcdInsetDark)
            .cursor_pointer().on_click((_e, clickCx) => view.toggleUsage(true, clickCx)).child(
              etched(
                div().text_size(10).font_medium()
                  .text_color(view.quotaFailed ? t.blocked : p.lcdUnitFocus).child(
                    view.quotaFailed
                      ? "QUOTA UNAVAILABLE · CLICK TO OPEN"
                      : "CHECKING ACCOUNT QUOTAS…",
                  ),
              ),
            )
        : h_flex().w_full().h(32).px(isNarrow ? 4 : 6).py(3).gap(isNarrow ? 3 : 5)
            .items_center().rounded(2).bg(p.lcdBg).border_t_1().border_l_1()
            .border_color(p.lcdInsetDark).children(
              colHandles.slice(0, 6).map(({ col, handle }) => {
                const isLow = col.pct !== null && col.pct <= 20;
                const isMid = col.pct !== null && col.pct > 20 && col.pct <= 50;
                const barColor = col.unavailable
                  ? p.lcdOff
                  : isLow
                    ? t.blocked
                    : isMid
                      ? p.lcdPeak
                      : p.lcdPhosphor;
                const textColor = col.unavailable
                  ? p.lcdUnitIdle
                  : isLow
                    ? t.blocked
                    : isMid
                      ? p.lcdPeak
                      : p.lcdInkFocus;
                const barMax = 20;
                const fillH =
                  col.pct === null
                    ? 0
                    : Math.max(col.pct > 0 ? 2 : 0, Math.round((col.pct / 100) * barMax));
                const isInspected = inspected?.id === col.id;
                const isDense = isNarrow && colHandles.length >= 5;

                let btn = Button.new(`usage-col-${col.id}`).tab_stop(true).flex_1().min_w(0)
                  .h(26).px(isDense ? 2.5 : isNarrow ? 3 : 4)
                  .gap(isDense ? 2.5 : isNarrow ? 3 : 5).flex().items_center().rounded(2)
                  .bg(isInspected ? p.lcdSlotHover : p.lcdSlotBg).border_1()
                  .border_color(isInspected ? p.lcdSlotBorder : p.lcdDivider).cursor_pointer()
                  .tooltip(col.detail).accessibility_label(col.detail)
                  .hover((s) => s.bg(p.lcdSlotHover).border_color(p.lcdSlotBorder))
                  .focus((s) => s.border_1().border_color(p.lcdPeak))
                  .on_hover((over, hoverCx) => {
                    const next = over
                      ? col.id
                      : view.hoveredUsageCol === col.id
                        ? ""
                        : view.hoveredUsageCol;
                    if (next !== view.hoveredUsageCol) {
                      view.hoveredUsageCol = next;
                      hoverCx.notify();
                    }
                  }).on_key_down((ev, keyCx) => {
                    if (ev.key === "enter" || ev.key === " ") {
                      keyCx.stop_propagation();
                      view.toggleUsage(true, keyCx);
                    }
                  }).on_click((_e, clickCx) => {
                    clickCx.stop_propagation();
                    view.toggleUsage(true, clickCx);
                  });
                if (handle) btn = btn.track_focus(handle);

                return btn.child(
                    div().relative().w(6).h(barMax).flex_none().rounded(1).bg(p.lcdBg)
                      .border_1().border_color(col.unavailable ? p.lcdDivider : p.lcdSlotBorder)
                      .flex().items_end().when(fillH > 0, (track) =>
                        track.child(div().w_full().h(fillH).rounded(0.5).bg(barColor)),
                      ).when(col.unavailable, (track) =>
                        track.items_center().justify_center()
                          .child(div().w(4).h(1).bg(p.lcdUnitIdle)),
                      ),
                  ).child(
                    v_flex().flex_1().min_w(0).justify_center().gap(0.5).child(
                        etched(
                          div().w_full().truncate().text_size(9.5).font_semibold()
                            .text_color(textColor)
                            .child(col.unavailable ? (col.stale ? "STL" : "N/A") : `${col.pct}%`),
                        ),
                      ).child(
                        etched(
                          div().w_full().truncate().text_size(isDense ? 8 : 8.5).font_medium()
                            .text_color(p.lcdUnitFocus).child(
                              col.unavailable
                                ? `${col.short} —`
                                : `${col.short}${isDense ? "" : " "}${col.windowLabel}`,
                            ),
                        ),
                      ),
                  );
              }),
            );

    eqTray = div().relative().flex_none().w_full().px(8).pt(5).pb(5).border_t_1()
      .border_color(t.border).child(ampBrushedBg(p.barTop, p.barBot)).child(
        div().w_full().rounded(2).border_r_1().border_b_1().border_color(p.lcdInsetLight)
          .child(eqWell),
      );
  }

  const toggleHint = isOpen ? "Collapse usage drawer" : "Open usage drawer";
  const isToggleFocused = Boolean(view.drawerFocus?.is_focused?.());
  const inspectedReset = inspected?.reset ? ` · ${inspected.reset.toUpperCase()}` : "";
  const inspectedText = inspected
    ? inspected.unavailable
      ? `${inspected.account.toUpperCase()} · UNAVAILABLE`
      : `${inspected.account.toUpperCase()} · ${inspected.windowLabel} ${inspected.pct}%${inspectedReset}`
    : "";
  const toggleBar = div().flex_none().w_full().h(USAGE_TOGGLE_HEIGHT).tooltip(toggleHint).child(
      Toggle.new("usage-toggle").pressed(isOpen).track_focus(view.drawerFocus).tab_stop(true)
        .accessibility_label(isOpen ? toggleHint : summaryA11y).cursor_pointer().relative()
        .flex().items_center().w_full().h(USAGE_TOGGLE_HEIGHT).text_color(t.foreground)
        .border_t_1().border_color(t.border)
        .on_change((next, toggleCx) => view.toggleUsage(next, toggleCx))
        .child(ampBrushedBg(p.barTop, p.barBot)).child(
          h_flex().id("usage-hover").flex_1().min_w(0).h(26).items_center().gap(7).mx(4)
            .px(GUTTER - 4).rounded(2).border_1()
            .border_color(isToggleFocused ? t.accent : "#00000000")
            .hover((style) => style.bg(t.hover)).child(
              etched(
                div().flex_none().text_size(10).font_semibold().text_color(p.sectionLabel)
                  .child("USAGE"),
              ),
            ).when(Boolean(inspected), (el) =>
              el.child(
                etched(
                  div().flex_1().min_w(0).truncate().text_size(9.5).font_medium()
                    .text_color(inspected.unavailable ? t.dim : p.lcdPeak)
                    .child(inspectedText),
                ),
              ),
            ).when(!inspected, (el) =>
              el.child(ampGrooves(p, 4)).child(
                  etched(
                    div().flex_none().text_size(9.5).font_semibold().text_color(statusColor)
                      .child(statusText),
                  ),
                ),
            ).child(renderDisclosureChevron(view, "usage-chevron", isOpen, t.accent, 12)),
        ),
    );

  return v_flex().flex_none().w_full().child(eqTray || div().flex_none().h(0)).child(toggleBar);
}
