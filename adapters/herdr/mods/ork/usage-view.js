// Quota, credit balances, manual API wallets, and API spending drawer views for `ork`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import { formatRelativeAge, harnessIconSpec } from "./shared/identity.js";
import { API_WALLETS, balanceEditor, quotaWindow, walletBalance } from "./shared/quota.js";
import {
  control,
  CONTROL_HEIGHT,
  GUTTER,
  monoFontFamily,
  renderHarnessIcon,
  renderInput,
  renderQuietButton,
  TYPE,
} from "./ui.js";

function renderQuotaLabel(acc, t) {
  const icon = harnessIconSpec(acc.provider);
  return h_flex()
    .min_w(0)
    .gap(7)
    .items_center()
    .child(renderHarnessIcon(icon.icon, icon.tint, 14, t.muted))
    .child(
      div()
        .min_w(0)
        .truncate()
        .text_size(TYPE.body)
        .font_semibold()
        .text_color(t.foreground)
        .tooltip(acc.label)
        .child(acc.label),
    );
}

function renderQuotaCell(label, percent, reset, resetAt, acc, t) {
  const cell = quotaWindow(percent, acc.isRemaining, reset, resetAt);
  const value = cell.value;
  const isWarning = value != null && value <= 15;
  const tone = isWarning ? t.blocked : t.working;
  const missing = cell.status === "No data" ? "No data" : "Pending";
  const text = value == null ? missing : value + "%";
  const detail = [label, text, cell.status !== text && cell.status, cell.reset]
    .filter(Boolean)
    .join(" · ");
  const valueColor = isWarning ? t.blocked : t.foreground;
  const isStandard = label === "5h" || label === "7d";
  const caption =
    cell.countdown && isStandard
      ? cell.countdown
      : [label, cell.countdown].filter(Boolean).join(" · ");
  return h_flex()
    .flex_1()
    .min_w(0)
    .h(24)
    .px(5)
    .gap(4)
    .items_center()
    .rounded(6)
    .bg(t.canvas)
    .tooltip(detail)
    .accessibility_label(detail)
    .child(div().flex_none().text_size(TYPE.meta).font_medium().text_color(t.muted).child(caption))
    .child(
      div()
        .flex_1()
        .min_w(0)
        .h(9)
        .rounded(4)
        .bg(t.border)
        .when(value > 0, (el) => el.child(div().w(value + "%").h_full().rounded(4).bg(tone))),
    )
    .child(
      div()
        .text_size(TYPE.meta)
        .flex_none()
        .font_semibold()
        .text_color(value == null ? t.muted : valueColor)
        .child(text),
    );
}

function renderQuotaPool(acc, t) {
  const age = formatRelativeAge(acc.fetchedAt) || "Age unknown";
  const status = acc.stale?.split(" · ", 1)[0] || (acc.unavailable ? "Unavailable" : "");
  const other = acc.otherWindows || [];
  const hasFive = acc.fiveHour != null || acc.fiveResetAt != null || Boolean(acc.fiveReset);
  const hasWeek = acc.weekly != null || acc.weekResetAt != null || Boolean(acc.weekReset);
  const isStandard = hasFive || hasWeek;
  const bankedNote =
    acc.bankedResets > 0
      ? `${acc.bankedResets} banked reset${acc.bankedResets === 1 ? "" : "s"}`
      : "";
  return v_flex()
    .w_full()
    .flex_none()
    .px(GUTTER)
    .py(6)
    .gap(4)
    .border_b_1()
    .border_color(t.border)
    .child(
      h_flex()
        .w_full()
        .gap(8)
        .items_center()
        .child(
          div()
            .min_w(0)
            .flex_1()
            .tooltip([acc.label, acc.accountId, bankedNote].filter(Boolean).join(" · "))
            .child(renderQuotaLabel(acc, t)),
        )
        .child(
          div()
            .flex_none()
            .text_size(TYPE.meta)
            .text_color(status === "Stale" ? t.accent : t.muted)
            .tooltip("Monitor · " + age)
            .child(status === "Stale" ? "Stale · " + age : age),
        ),
    )
    .when(Boolean(status && status !== "Stale"), (el) =>
      el.child(div().text_size(TYPE.meta).font_semibold().text_color(t.accent).child(status)),
    )
    .when(!isStandard && other.length === 0 && !acc.unavailable, (el) =>
      el.child(div().text_size(TYPE.meta).text_color(t.muted).child("No data")),
    )
    .when(isStandard && !acc.unavailable, (el) =>
      el.child(
        h_flex()
          .w_full()
          .items_start()
          .gap(8)
          .when(hasFive, (line) =>
            line.child(renderQuotaCell("5h", acc.fiveHour, acc.fiveReset, acc.fiveResetAt, acc, t)),
          )
          .when(hasWeek, (line) =>
            line.child(renderQuotaCell("7d", acc.weekly, acc.weekReset, acc.weekResetAt, acc, t)),
          ),
      ),
    )
    .children(
      other.map((item) =>
        h_flex()
          .w_full()
          .child(renderQuotaCell(item.windowLabel, item.percent, item.reset, item.resetAt, acc, t)),
      ),
    );
}

function renderApiWallet(view, wallet, t) {
  const key = `ork.balance.${wallet.id}`;
  const reading = view.walletReading(wallet.id);
  const balance = walletBalance(reading);
  const isEditing = view.editingWallet === key;
  const action = balance ? "Edit" : "Set balance";
  return v_flex()
    .w_full()
    .flex_none()
    .px(GUTTER)
    .py(6)
    .gap(4)
    .border_b_1()
    .border_color(t.border)
    .child(
      h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(6)
        .child(
          control(`billing-${wallet.id}`, t)
            .flex()
            .items_center()
            .h(CONTROL_HEIGHT)
            .accessibility_label("Open " + wallet.label + " billing dashboard")
            .text_size(TYPE.meta)
            .font_medium()
            .text_color(t.working)
            .tooltip("Open billing dashboard")
            .hover((el) => el.text_color(t.accent))
            .on_click((_event, cx) => cx.open_url(wallet.url))
            .child(`${wallet.label} ↗`),
        )
        .child(
          h_flex()
            .gap(6)
            .items_center()
            .when(!isEditing && !balance, (el) =>
              el.child(
                div()
                  .text_size(TYPE.meta)
                  .text_color(t.muted)
                  .tooltip("API keys cannot read your balance. Open billing to check it.")
                  .child("Not set"),
              ),
            )
            .when(!isEditing && Boolean(balance), (el) =>
              el.child(div().text_size(TYPE.body).font_semibold().child(balance.amount)),
            )
            .child(
              renderQuietButton(
                `edit-${wallet.id}`,
                isEditing ? "Cancel" : action,
                t,
                (_ev, cx) => {
                  view.editingWallet = isEditing ? null : key;
                  const editor = balanceEditor(reading);
                  view.balanceCurrency = editor.currency;
                  view.balanceInput.set_value(editor.amount);
                  if (!isEditing) view.balanceInput.focus();
                  cx.notify();
                },
              ),
            ),
        ),
    )
    .when(wallet.id === "gemini", (row) =>
      row.child(div().text_size(TYPE.meta).text_color(t.muted).child("Prepaid + eligible credits")),
    )
    .when(isEditing, (row) =>
      row.child(
        h_flex()
          .w_full()
          .gap(6)
          .items_center()
          .children(
            [...new Set(["USD", "CAD", view.balanceCurrency])].map((currency) =>
              renderQuietButton(
                `currency-${wallet.id}-${currency}`,
                currency,
                t,
                (_event, cx) => {
                  view.balanceCurrency = currency;
                  view.balanceInput.focus();
                  cx.notify();
                },
                { primary: view.balanceCurrency === currency },
              ),
            ),
          )
          .child(renderInput(view, view.balanceInput, t))
          .child(
            renderQuietButton("save-balance", "Save", t, (_ev, cx) => view.saveBalance(cx)),
          ),
      ),
    )
    .when(!isEditing && Boolean(balance), (row) =>
      row.child(
        div()
          .text_size(TYPE.meta)
          .text_color(t.muted)
          .child([balance.status, balance.detail].filter(Boolean).join(" · ")),
      ),
    );
}

function renderAmount(view, acc, amount, color, t, mono, details = []) {
  const canExpand = Boolean(acc.isCredits) && details.length > 0;
  const isExpanded = canExpand && view.expandedCredit === acc.id;
  const row = canExpand
    ? control(`credit-${acc.id}`, t)
        .items_start()
        .accessibility_label((isExpanded ? "Hide " : "Show ") + acc.label + " details")
        .flex()
        .flex_col()
        .on_click((_event, cx) => {
          view.expandedCredit = isExpanded ? null : acc.id;
          cx.notify();
        })
    : v_flex();
  return row
    .w_full()
    .flex_none()
    .px(GUTTER)
    .pt(canExpand ? 2 : 7)
    .pb(7)
    .gap(4)
    .border_b_1()
    .border_color(t.border)
    .child(
      h_flex()
        .w_full()
        .items_center()
        .when(canExpand, (line) =>
          line
            .id("credit-hover-" + acc.id)
            .h(CONTROL_HEIGHT)
            .rounded(6)
            .hover((style) => style.bg(t.hover)),
        )
        .justify_between()
        .gap(8)
        .child(
          h_flex()
            .flex_1()
            .min_w(0)
            .items_center()
            .gap(4)
            .child(renderQuotaLabel(acc, t))
            .when(canExpand, (el) =>
              el.child(
                div()
                  .text_color(t.muted)
                  .text_size(TYPE.meta)
                  .child(isExpanded ? "Hide ▴" : "Details ▾"),
              ),
            ),
        )
        .child(
          div()
            .flex_none()
            .text_size(TYPE.body)
            .font_semibold()
            .text_color(acc.stale ? t.accent : color)
            .when(Boolean(mono), (value) => value.font_family(mono))
            .child(amount),
        ),
    )
    .when(acc.isCredits, (el) =>
      el.child(
        div()
          .pl(21)
          .text_size(TYPE.meta)
          .text_color(t.dim)
          .child("Provider · " + (formatRelativeAge(acc.fetchedAt) || "age unknown")),
      ),
    )
    .when(Boolean(acc.stale), (r) =>
      r.child(div().text_size(TYPE.meta).text_color(t.accent).child(acc.stale)),
    )
    .when(!canExpand || isExpanded, (el) =>
      el.children(
        details.map((line) => div().pl(21).text_size(TYPE.meta).text_color(t.muted).child(line)),
      ),
    );
}

export function renderQuota(view, t) {
  const mono = monoFontFamily();
  const balances = view.quotaAccounts.filter((acc) => acc.isCredits);
  const credits = balances.filter((acc) => !acc.isApiWallet);
  const apiBalances = balances.filter((acc) => acc.isApiWallet);
  const renderBalance = (acc) =>
    renderAmount(
      view,
      acc,
      acc.creditsText,
      acc.depleted ? t.blocked : t.done,
      t,
      mono,
      acc.details,
    );
  const usage = view.apiUsage;
  const cacheLabel = view.showingCache ? "Cached quotas" : "No successful refresh yet";
  const windows = view.quotaAccounts.filter((acc) => !acc.isCredits);
  const heading = (title) =>
    h_flex()
      .w_full()
      .flex_none()
      .px(GUTTER)
      .py(6)
      .bg(t.canvas)
      .items_center()
      .justify_between()
      .child(div().text_size(TYPE.body).font_semibold().text_color(t.foreground).child(title));
  const isWide = view.deckWidth >= 640;
  const column = () =>
    v_flex()
      .min_w(0)
      .when(isWide, (el) => el.flex_1())
      .when(!isWide, (el) => el.w_full().flex_none());

  const wallets = column()
    .child(heading("API balances"))
    .children(apiBalances.map(renderBalance))
    .children(
      API_WALLETS.filter((wallet) => balances.every((acc) => acc.accountId !== wallet.id)).map(
        (wallet) => renderApiWallet(view, wallet, t),
      ),
    );

  const spending = column()
    .child(heading("API spending"))
    .when(usage.length === 0, (el) =>
      el.child(div().p(12).text_size(TYPE.body).text_color(t.muted).child("No spending reports")),
    )
    .children(
      usage.map((acc) =>
        renderAmount(view, acc, acc.amount, t.working, t, mono, [
          [acc.source, formatRelativeAge(acc.fetchedAt), acc.period, acc.stale]
            .filter(Boolean)
            .join(" · "),
        ]),
      ),
    );

  return v_flex()
    .flex_1()
    .min_h(0)
    .w_full()
    .overflow_y_scrollbar()
    .child(
      h_flex()
        .w_full()
        .flex_none()
        .px(GUTTER)
        .py(7)
        .items_center()
        .justify_between()
        .child(
          div()
            .text_size(TYPE.meta)
            .text_color(t.muted)
            .child(
              view.quotaUpdatedAt
                ? "Last successful refresh · " + view.quotaUpdatedAt
                : cacheLabel,
            ),
        )
        .when(view.isFetchingQuota, (el) =>
          el.child(div().text_size(TYPE.meta).text_color(t.working).child("Updating…")),
        ),
    )
    .when(view.quotaFailed, (el) =>
      el.child(
        div()
          .px(GUTTER)
          .pb(8)
          .text_size(TYPE.body)
          .font_semibold()
          .text_color(t.blocked)
          .child(
            view.quotaUpdatedAt || view.showingCache
              ? "Quota refresh failed · showing stale data"
              : "Quota refresh failed · try again",
          ),
      ),
    )
    .child(heading("Quota remaining"))
    .when(windows.length === 0, (el) =>
      el.child(
        div()
          .p(12)
          .text_size(TYPE.body)
          .text_color(t.dim)
          .child(view.isFetchingQuota ? "Loading quotas…" : "No quota readings"),
      ),
    )
    .children(windows.map((acc) => renderQuotaPool(acc, t)))
    .when(credits.length > 0, (el) =>
      el.child(heading("Credit balances")).children(credits.map(renderBalance)),
    )
    .child(
      (isWide ? h_flex().items_start().gap(12) : v_flex())
        .w_full()
        .flex_none()
        .child(wallets)
        .child(spending),
    );
}
