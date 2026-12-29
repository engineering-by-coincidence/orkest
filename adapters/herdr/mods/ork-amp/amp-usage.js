// QUOTA MONITOR VFD glass view: provider groups, Kiro credit-part details, Codex banked resets,
// OpenRouter API spending, and manual API wallets for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import {
  renderAmount,
  renderFiveHourGauge,
  renderQuotaCell,
  renderWeeklyGauge,
} from "./amp-usage-gauges.js";
import { renderApiWallet } from "./amp-wallets.js";
import {
  ampPal,
  etched,
  GUTTER,
  monoFontFamily,
  renderHarnessIcon,
  renderQuietButton,
} from "./amp-widgets.js";
import { ampBrushedBg, ampGrooves, ampVfdGlassBg } from "./shared/amp-ui.js";
import { formatRelativeAge, harnessIconSpec } from "./shared/identity.js";
import { API_WALLETS } from "./shared/quota.js";

function groupQuotaByProvider(windows) {
  const groups = [];
  const byKey = new Map();
  for (const acc of windows) {
    const parts = String(acc.label || acc.provider || "Account").split(/\s*·\s*/u)
      .map((s) => s.trim()).filter(Boolean);
    const providerTitle = parts[0] || acc.provider || "Account";
    const subLabel = parts.slice(1).join(" · ");
    const key = providerTitle.toLowerCase();
    let group = byKey.get(key);
    if (!group) {
      group = { key, title: providerTitle, provider: acc.provider || providerTitle, items: [] };
      byKey.set(key, group);
      groups.push(group);
    }
    group.items.push({ acc, subLabel });
  }
  return groups;
}

function renderQuotaPoolEntry(view, acc, subLabel, groupAge, t) {
  const p = ampPal(t);
  const isNarrow = view.deckWidth > 0 && view.deckWidth < 330;
  const age = formatRelativeAge(acc.fetchedAt) || "Age unknown";
  const status = acc.stale?.split(" · ", 1)[0] || (acc.unavailable ? "Unavailable" : "");
  const other = acc.otherWindows || [];
  const hasFive = acc.fiveHour != null || acc.fiveResetAt != null || Boolean(acc.fiveReset);
  const hasWeek = acc.weekly != null || acc.weekResetAt != null || Boolean(acc.weekReset);
  const isStandard = hasFive || hasWeek;
  const showItemAge = Boolean(status === "Stale" || (age && groupAge && age !== groupAge));
  const bankedNote =
    typeof acc.bankedResets === "number" && acc.bankedResets > 0
      ? acc.bankedResets === 1
        ? "1 banked reset"
        : `${acc.bankedResets} banked resets`
      : "";

  return v_flex().w_full().gap(2).when(Boolean(subLabel || showItemAge), (el) =>
      el.child(
        h_flex().w_full().h(13).gap(8).items_center()
          .tooltip([acc.label, acc.accountId, bankedNote].filter(Boolean).join(" · ")).child(
            etched(
              div().flex_1().min_w(0).truncate().text_size(9).font_medium()
                .text_color(p.lcdUnitFocus).child(String(subLabel || acc.label).toUpperCase()),
            ),
          ).when(showItemAge, (row) =>
            row.child(
              etched(
                div().flex_none().text_size(8.5).font_medium()
                  .text_color(status === "Stale" ? p.lcdPeak : p.lcdUnitIdle)
                  .tooltip("Monitor · " + age)
                  .child((status === "Stale" ? "STALE · " + age : age).toUpperCase()),
              ),
            ),
          ),
      ),
    ).when(Boolean(status && status !== "Stale"), (el) =>
      el.child(
        etched(div().text_size(9).font_semibold().text_color(p.lcdPeak).child(status.toUpperCase())),
      ),
    ).when(!isStandard && other.length === 0 && !acc.unavailable, (el) =>
      el.child(etched(div().text_size(9).text_color(p.lcdUnitIdle).child("NO DATA"))),
    ).when(hasWeek && !acc.unavailable, (el) =>
      el.child(
        h_flex().w_full().h(18).items_center().child(renderWeeklyGauge(view, acc, t))
          .when(!isNarrow, (row) => row
            .child(div().w(1).h(11).mx(7).flex_none().bg(hasFive ? p.lcdDivider : "#00000000"))
            .child(renderFiveHourGauge(acc, hasFive, t))),
      ),
    ).when((!hasWeek || isNarrow) && hasFive && !acc.unavailable, (el) =>
      el.child(renderQuotaCell("5h", acc.fiveHour, acc.fiveReset, acc.fiveResetAt, acc, t)),
    ).when(other.length > 0, (el) =>
      el.child(
        v_flex().w_full().gap(3).children(
            other.map((item) =>
              renderQuotaCell(item.windowLabel, item.percent, item.reset, item.resetAt, acc, t),
            ),
          ),
      ),
    );
}

function renderQuotaProviderGroup(view, group, t) {
  const p = ampPal(t);
  const icon = harnessIconSpec(group.provider);
  const freshestMs = group.items.reduce(
    (best, { acc }) =>
      Number.isFinite(acc.fetchedAt) && acc.fetchedAt > best ? acc.fetchedAt : best,
    0,
  );
  const groupAge = freshestMs ? formatRelativeAge(freshestMs) : "";
  const anyStale = group.items.every(({ acc }) => Boolean(acc.stale));

  return v_flex().w_full().flex_none().px(10).py(7).gap(5).border_b_1()
    .border_color(p.lcdDivider).child(
      h_flex().w_full().h(15).gap(6).items_center().child(
          h_flex().w(13).flex_none().items_center().justify_center()
            .child(renderHarnessIcon(icon.icon, icon.tint, 12.5, p.lcdUnitFocus)),
        ).child(
          etched(
            div().flex_none().text_size(10).font_bold().text_color(p.lcdInkFocus)
              .child(String(group.title).toUpperCase()),
          ),
        ).child(div().flex_1()).when(Boolean(groupAge), (el) =>
          el.child(
            etched(
              div().flex_none().text_size(8.5).font_medium()
                .text_color(anyStale ? p.lcdPeak : p.lcdUnitIdle)
                .tooltip("Monitor · " + groupAge)
                .child((anyStale ? "STALE · " + groupAge : groupAge).toUpperCase()),
            ),
          ),
        ),
    ).children(
      group.items.map(({ acc, subLabel }) => renderQuotaPoolEntry(view, acc, subLabel, groupAge, t)),
    );
}

export function renderQuota(view, t) {
  const p = ampPal(t);
  const mono = monoFontFamily();
  const balances = view.quotaAccounts.filter((acc) => acc.isCredits);
  const credits = balances.filter((acc) => !acc.isApiWallet);
  const apiBalances = balances.filter((acc) => acc.isApiWallet);
  const renderBalance = (acc) =>
    renderAmount(
      view,
      acc,
      acc.creditsText,
      acc.depleted ? t.blocked : t.foreground,
      t,
      mono,
      acc.details,
    );
  const usage = view.apiUsage;
  const cacheLabel = view.showingCache ? "CACHED QUOTAS" : "NO SUCCESSFUL REFRESH YET";
  const windows = view.quotaAccounts.filter((acc) => !acc.isCredits);

  const vfdHeading = (title, count = null, countColor = p.lcdUnitFocus) =>
    h_flex().w_full().flex_none().h(22).px(10).gap(6).items_center().bg(p.lcdSlotBg)
      .border_b_1().border_color(p.lcdDivider).child(
        etched(
          div().flex_none().text_size(9).font_semibold().text_color(p.lcdUnitFocus)
            .child(title.toUpperCase()),
        ),
      ).child(div().flex_1().h(1).bg(p.lcdDivider).opacity(0.65)).when(count != null, (el) =>
        el.child(
          etched(
            div().flex_none().text_size(9).font_bold().text_color(countColor).child(String(count)),
          ),
        ),
      );

  const isWide = view.deckWidth >= 640;
  const column = () =>
    v_flex().min_w(0).when(isWide, (el) => el.flex_1())
      .when(!isWide, (el) => el.w_full().flex_none());

  const wallets = column().child(vfdHeading("API balances"))
    .children(apiBalances.map(renderBalance)).children(
      API_WALLETS.filter((wallet) => balances.every((acc) => acc.accountId !== wallet.id)).map(
        (wallet) => renderApiWallet(view, wallet, t),
      ),
    );

  const spending = column()
    .child(vfdHeading("API spending", usage.length || null, p.lcdPhosphor))
    .when(usage.length === 0, (el) =>
      el.child(
        etched(
          div().px(10).py(7).text_size(9.5).text_color(p.lcdUnitIdle).child("NO SPENDING REPORTS"),
        ),
      ),
    ).children(
      usage.map((acc) =>
        renderAmount(view, acc, acc.amount, t.foreground, t, mono, [
          [acc.source, formatRelativeAge(acc.fetchedAt), acc.period, acc.stale].filter(Boolean)
            .join(" · "),
        ]),
      ),
    );

  const isDockWide = view.isUsageDock && view.deckWidth >= 780;
  const quotaSection = v_flex().min_w(0).when(isDockWide, (el) => el.flex_1())
    .when(!isDockWide, (el) => el.w_full().flex_none())
    .child(vfdHeading("Quota remaining", windows.length || null, p.lcdPhosphor))
    .when(windows.length === 0, (el) =>
      el.child(
        etched(
          div().px(10).py(10).text_size(9.5).text_color(p.lcdUnitIdle)
            .child(view.isFetchingQuota ? "LOADING QUOTAS…" : "NO QUOTA READINGS"),
        ),
      ),
    ).children(
      groupQuotaByProvider(windows).map((group) => renderQuotaProviderGroup(view, group, t)),
    );

  const balancesAndSpending = v_flex().min_w(0)
    .when(isDockWide, (el) => el.flex_1().border_l_1().border_color(p.lcdDivider))
    .when(!isDockWide, (el) => el.w_full().flex_none()).when(credits.length > 0, (el) =>
      el.child(vfdHeading("Credit balances", credits.length, p.lcdPeak))
        .children(credits.map(renderBalance)),
    ).child(
      (isWide && !isDockWide ? h_flex().items_start().gap(8) : v_flex()).w_full().flex_none()
        .child(wallets).child(spending),
    );

  return v_flex().flex_1().min_h(0).w_full().bg(t.chrome).child(
      h_flex().relative().w_full().flex_none().h(26).px(GUTTER).gap(6).border_b_1()
        .border_color(t.border).items_center().child(ampBrushedBg(p.barTop, p.barBot)).child(
          div().size(5).flex_none().rounded_full()
            .bg(view.quotaFailed ? t.blocked : p.lcdPhosphor),
        ).child(
          etched(
            div().flex_none().text_size(10).font_semibold().text_color(p.sectionLabel)
              .child("QUOTA MONITOR"),
          ),
        ).child(ampGrooves(p, 6)).child(
          etched(
            div().flex_none().text_size(9.5).font_medium().text_color(t.dim)
              .child(view.quotaUpdatedAt ? `REFRESHED ${view.quotaUpdatedAt}` : cacheLabel),
          ),
        ).when(view.isFetchingQuota, (el) =>
          el.child(
            etched(
              div().text_size(9.5).font_semibold().text_color(p.lcdPhosphor).child("UPDATING…"),
            ),
          ),
        ).when(view.isUsageDock, (el) =>
          el.child(
            renderQuietButton(
              "usage-dock-sync",
              view.isFetchingQuota ? "SYNCING" : "SYNC",
              t,
              (_ev, syncCx) => view.refreshSoon(syncCx, { forceQuota: true }),
            ).h(18).px(7).text_size(9).tooltip("Refresh quotas, balances & spending"),
          ),
        ),
    ).child(
      div().flex_1().min_h(0).w_full().p(6).child(
          div().size_full().rounded(2).border_r_1().border_b_1().border_color(p.lcdInsetLight)
            .child(
              v_flex().relative().size_full().overflow_hidden().rounded(2).border_t_1()
                .border_l_1().border_color(p.lcdInsetDark).bg(p.lcdBg).child(ampVfdGlassBg(p))
                .child(
                  v_flex().flex_1().min_h(0).w_full().overflow_y_scrollbar()
                    .when(view.quotaFailed, (el) =>
                      el.child(
                        div().px(10).py(6).border_b_1().border_color(p.lcdDivider).text_size(10)
                          .font_medium().text_color(t.blocked).child(
                            view.quotaUpdatedAt || view.showingCache
                              ? "Quota refresh failed · showing stale data"
                              : "Quota refresh failed · try again",
                          ),
                      ),
                    ).child(
                      (isDockWide ? h_flex().items_start() : v_flex()).w_full().flex_none()
                        .child(quotaSection).child(balancesAndSpending),
                    ),
                ),
            ),
        ),
    );
}
