// VFD quota gauges (20-segment 7D bar with pace tick, 5H burst pips, credit disclosure rows) for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import {
  ampPal,
  control,
  etched,
  renderDisclosureChevron,
  renderHarnessIcon,
} from "./amp-widgets.js";
import { formatRelativeAge, harnessIconSpec } from "./shared/identity.js";
import { quotaWindow } from "./shared/quota.js";

function renderQuotaLabel(acc, t) {
  const p = ampPal(t);
  const icon = harnessIconSpec(acc.provider);
  return h_flex().min_w(0).gap(6).items_center().child(
      h_flex().w(13).flex_none().items_center().justify_center()
        .child(renderHarnessIcon(icon.icon, icon.tint, 12.5, p.lcdUnitFocus)),
    ).child(
      etched(
        div().min_w(0).truncate().text_size(10).font_bold().text_color(p.lcdInkFocus)
          .tooltip(acc.label).child(String(acc.label || "").toUpperCase()),
      ),
    );
}

export function renderAmount(view, acc, amount, color, t, mono, details = []) {
  const p = ampPal(t);
  const canExpand = Boolean(acc.isCredits) && details.length > 0;
  const isExpanded = canExpand && view.expandedCredit === acc.id;
  const row = canExpand
    ? control(`credit-${acc.id}`, t).w_full().items_start()
        .accessibility_label((isExpanded ? "Hide " : "Show ") + acc.label + " details")
        .tooltip(isExpanded ? "Hide details" : "Details").flex().flex_col()
        .hover((style) => style.bg(p.lcdSlotHover)).on_click((_event, cx) => {
          view.expandedCredit = isExpanded ? null : acc.id;
          cx.notify();
        })
    : v_flex();
  const amountInk = acc.stale ? p.lcdPeak : color === t.blocked ? t.blocked : p.lcdInkFocus;

  return row.w_full().flex_none().px(10).py(6).gap(2).border_b_1().border_color(p.lcdDivider)
    .when(isExpanded, (el) => el.bg(p.lcdSlotHover)).child(
      h_flex().w_full().h(18).items_center().justify_between().gap(8)
        .child(h_flex().flex_1().min_w(0).items_center().child(renderQuotaLabel(acc, t))).child(
          h_flex().flex_none().items_center().gap(5).child(
              div().flex_none().text_size(10.5).font_bold().text_color(amountInk)
                .when(Boolean(mono), (value) => value.font_family(mono)).child(amount),
            ).when(canExpand, (el) =>
              el.child(
                renderDisclosureChevron(
                  view,
                  `credit-chevron-${acc.id}`,
                  isExpanded,
                  p.lcdUnitIdle,
                  10,
                ),
              ),
            ),
        ),
    ).when(acc.isCredits, (el) =>
      el.child(
        etched(
          div().pl(19).text_size(8.5).text_color(p.lcdUnitIdle).child(
              ("PROVIDER · " + (formatRelativeAge(acc.fetchedAt) || "AGE UNKNOWN")).toUpperCase(),
            ),
        ),
      ),
    ).when(Boolean(acc.stale), (r) =>
      r.child(
        etched(
          div().pl(19).text_size(8.5).font_semibold().text_color(p.lcdPeak)
            .child(acc.stale.toUpperCase()),
        ),
      ),
    ).when(!canExpand || isExpanded, (el) =>
      el.when(details.length > 0, (inner) =>
        inner.child(
          v_flex().w_full().pl(19)
            .when(canExpand, (box) => box.mt(3).pt(4).border_t_1().border_color(p.lcdDivider))
            .gap(2).children(
              details.map((line) =>
                etched(div().text_size(9).text_color(p.lcdUnitFocus).child(line)),
              ),
            ),
        ),
      ),
    );
}

export function renderQuotaCell(label, percent, reset, resetAt, acc, t) {
  const p = ampPal(t);
  const cell = quotaWindow(percent, acc.isRemaining, reset, resetAt);
  const value = cell.value;
  const isLow = value != null && value <= 20;
  const isMid = value != null && value > 20 && value <= 50;
  const barColor = isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdPhosphor;
  const valueColor = isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdInkFocus;
  const missing = cell.status === "No data" ? "N/A" : "…";
  const text = value == null ? missing : `${value}%`;
  const detail = [
    label,
    value == null ? cell.status : `${value}% remaining`,
    cell.status !== text && cell.status,
    cell.reset,
  ].filter(Boolean).join(" · ");
  const winTag = String(label || "").toUpperCase();
  const isStandardWin = winTag === "5H" || winTag === "7D";
  const countdown = cell.countdown ? cell.countdown.toUpperCase() : "—";
  const segCount = 18;
  const litSegments =
    value == null
      ? 0
      : Math.max(value > 0 ? 1 : 0, Math.round((Math.min(100, value) / 100) * segCount));

  return h_flex().w_full().h(18).items_center().tooltip(detail).accessibility_label(detail)
    .child(
      etched(
        div().flex_none().when(isStandardWin, (el) => el.w(18))
          .when(!isStandardWin, (el) => el.min_w(18).max_w(80).pr(6).truncate()).text_size(9)
          .font_semibold().text_color(p.lcdUnitIdle).child(winTag),
      ),
    ).child(
      h_flex().flex_1().min_w(48).h(6).gap(1.5).items_center().children(
          Array.from({ length: segCount }, (_, segIdx) =>
            div().flex_1().h_full().rounded(0.5)
              .bg(segIdx < litSegments ? barColor : p.vfdSegmentOff),
          ),
        ),
    ).child(
      etched(
        div().flex_none().w(34).pl(6).flex().justify_end().text_size(10.5).font_bold()
          .text_color(value == null ? p.lcdUnitIdle : valueColor).child(text),
      ),
    ).child(
      etched(
        div().flex_none().w(48).pl(6).flex().justify_end().text_size(9).font_medium()
          .text_color(cell.countdown ? p.lcdUnitIdle : p.lcdOff).child(countdown),
      ),
    );
}

export function renderFiveHourGauge(acc, hasFive, t) {
  const p = ampPal(t);
  const slotW = 116;
  if (!hasFive) return div().w(slotW).h(18).flex_none();

  const cell = quotaWindow(acc.fiveHour, acc.isRemaining, acc.fiveReset, acc.fiveResetAt);
  const value = cell.value;
  const isLow = value != null && value <= 20;
  const isMid = value != null && value > 20 && value <= 50;
  const isIdleFull = value === 100 && !cell.countdown;
  const pipColor = isLow
    ? t.blocked
    : isMid
      ? p.lcdPeak
      : isIdleFull
        ? p.lcdPhosphorDim
        : p.lcdPhosphor;
  const valueColor = isLow
    ? t.blocked
    : isMid
      ? p.lcdPeak
      : isIdleFull
        ? p.lcdUnitIdle
        : p.lcdUnitFocus;
  const missing = cell.status === "No data" ? "N/A" : "…";
  const text = value == null ? missing : `${value}%`;
  const litCells =
    value == null ? 0 : Math.max(value > 0 ? 1 : 0, Math.round((Math.min(100, value) / 100) * 5));
  const detail = [
    "5h burst",
    value == null ? cell.status : `${value}% remaining`,
    cell.status !== text && cell.status,
    cell.reset,
  ].filter(Boolean).join(" · ");

  return h_flex().w(slotW).h(18).flex_none().items_center().justify_between().gap(4)
    .tooltip(detail).accessibility_label(detail).child(
      etched(div().flex_none().text_size(8.5).font_semibold().text_color(p.lcdUnitIdle).child("5H")),
    ).child(
      h_flex().flex_none().items_center().gap(1).children(
          Array.from({ length: 5 }, (_, idx) =>
            div().w(2.5).h(7.5).rounded(0.5).bg(idx < litCells ? pipColor : p.vfdSegmentOff),
          ),
        ),
    ).child(
      etched(
        div().flex_none().w(24).flex().justify_end().text_size(9.5).font_semibold()
          .text_color(value == null ? p.lcdUnitIdle : valueColor).child(text),
      ),
    ).child(
      etched(
        div().flex_none().w(42).flex().justify_end().text_size(9).font_medium()
          .text_color(cell.countdown ? p.lcdUnitIdle : p.lcdOff).child(cell.countdown.toUpperCase() || "—"),
      ),
    );
}

export function renderWeeklyGauge(view, acc, t) {
  const p = ampPal(t);
  const isNarrow = view.deckWidth > 0 && view.deckWidth < 330;
  const cell = quotaWindow(acc.weekly, acc.isRemaining, acc.weekReset, acc.weekResetAt);
  const value = cell.value;
  const isLow = value != null && value <= 20;
  const isMid = value != null && value > 20 && value <= 50;
  const barColor = isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdPhosphor;
  const valueColor = isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdInkFocus;
  const missing = cell.status === "No data" ? "N/A" : "…";
  const text = value == null ? missing : `${value}%`;
  const countdown = cell.countdown ? cell.countdown.toUpperCase() : "—";
  const pacePct = Number.isFinite(acc.pacePct)
    ? Math.max(2, Math.min(98, Math.round(acc.pacePct)))
    : null;
  const showPaceTick = pacePct !== null && pacePct > 3 && pacePct < 97;
  const surplus = Number.isFinite(acc.surplusPts) ? Math.round(acc.surplusPts) : null;
  const detail = [
    "7d weekly",
    value == null ? cell.status : `${value}% remaining`,
    cell.reset,
    surplus !== null ? `${surplus > 0 ? "+" : ""}${surplus}% vs even pace` : "",
  ].filter(Boolean).join(" · ");
  const segCount = 20;
  const litSegments =
    value == null
      ? 0
      : Math.max(value > 0 ? 1 : 0, Math.round((Math.min(100, value) / 100) * segCount));

  return h_flex().flex_1().min_w(0).h(18).items_center().tooltip(detail)
    .accessibility_label(detail).child(
      etched(
        div().w(18).flex_none().text_size(9).font_semibold().text_color(p.lcdUnitIdle).child("7D"),
      ),
    ).child(
      h_flex().relative().flex_1().min_w(48).h(6).gap(1.5).items_center().children(
          Array.from({ length: segCount }, (_, segIdx) =>
            div().flex_1().h_full().rounded(0.5)
              .bg(segIdx < litSegments ? barColor : p.vfdSegmentOff),
          ),
        ).when(showPaceTick, (track) =>
          track.child(
            div().absolute().top(-1).bottom(-1).left(`${pacePct}%`).w(1.5).bg(p.lcdInkFocus)
              .opacity(0.85),
          ),
        ),
    ).child(
      etched(
        div().flex_none().w(34).pl(6).flex().justify_end().text_size(10.5).font_bold()
          .text_color(value == null ? p.lcdUnitIdle : valueColor).child(text),
      ),
    ).child(
      etched(
        div().flex_none().w(isNarrow ? 42 : 48).pl(6).flex().justify_end().text_size(9)
          .font_medium().text_color(cell.countdown ? p.lcdUnitIdle : p.lcdOff).child(countdown),
      ),
    );
}
