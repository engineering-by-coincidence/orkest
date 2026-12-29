// Individual VFD pool cutouts, empty state bay, and unavailable cell for the bottom `usage-dock` rack.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import { etched, renderHarnessIcon } from "./amp-widgets.js";
import { ampVfdGlassBg } from "./shared/amp-ui.js";
import { harnessIconSpec } from "./shared/identity.js";
import { quotaWindow } from "./shared/quota.js";

function poolDisplayName(acc) {
  const parts = String(acc.label || acc.provider || "Account").split(/\s*·\s*/u)
    .map((s) => s.trim()).filter(Boolean);
  const sub = parts.slice(1).join(" · ");
  if (!sub) return (parts[0] || acc.provider || "ACCOUNT").toUpperCase();
  return (
    sub.replace(/\ball models\b/iu, "").replace(/^\s*·\s*|\s*·\s*$/gu, "")
      .toUpperCase() || parts[0].toUpperCase()
  );
}

export function renderDockPoolCell(
  view,
  acc,
  idx,
  { creditsByProvider, poolWidth, isExpanded, isTight, p, t, tk },
) {
  const isCompact = poolWidth < 150;
  const icon = harnessIconSpec(acc.provider);
  const name = poolDisplayName(acc);
  const hasFive = acc.fiveHour != null || acc.fiveResetAt != null || Boolean(acc.fiveReset);
  const weekCell = quotaWindow(acc.weekly, acc.isRemaining, acc.weekReset, acc.weekResetAt);
  const fiveCell = hasFive
    ? quotaWindow(acc.fiveHour, acc.isRemaining, acc.fiveReset, acc.fiveResetAt)
    : null;
  const primary = weekCell.value != null ? weekCell : fiveCell || weekCell;
  const pct = primary.value;
  const isLow = pct != null && pct <= 20;
  const isMid = pct != null && pct > 20 && pct <= 50;
  const barColor =
    pct == null ? p.lcdOff : isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdPhosphor;
  const pctColor =
    pct == null ? p.lcdUnitIdle : isLow ? t.blocked : isMid ? p.lcdPeak : p.lcdInkFocus;
  const pacePct =
    weekCell.value != null && typeof acc.pacePct === "number" && Number.isFinite(acc.pacePct)
      ? Math.max(2, Math.min(98, Math.round(acc.pacePct)))
      : null;
  const fiveVal = fiveCell?.value;
  const fiveTime = fiveCell?.countdown?.toUpperCase();
  const fiveLow = fiveVal != null && fiveVal <= 20;
  const fiveMid = fiveVal != null && fiveVal > 20 && fiveVal <= 50;
  const fiveIdleFull = fiveVal === 100 && !fiveCell?.countdown;
  const fiveColor = fiveLow
    ? t.blocked
    : fiveMid
      ? p.lcdPeak
      : fiveIdleFull
        ? p.lcdPhosphorDim
        : p.lcdPhosphor;
  const fiveLit =
    fiveVal == null
      ? 0
      : Math.max(fiveVal > 0 ? 1 : 0, Math.round((Math.min(100, fiveVal) / 100) * 5));
  const provKey = String(acc.provider || "").toLowerCase();
  const creditShort = !hasFive ? creditsByProvider.get(provKey) || "" : "";

  const tooltipLines = [
    acc.label || name,
    weekCell.value != null
      ? `7d: ${weekCell.value}% remaining${weekCell.countdown ? ` (${weekCell.countdown})` : ""}`
      : "",
    fiveCell?.value != null
      ? `5h: ${fiveCell.value}% remaining${fiveCell.countdown ? ` (${fiveCell.countdown})` : ""}`
      : "",
    creditShort ? `Credits: ${creditShort}` : "",
  ].filter(Boolean);

  return div().flex_1().min_w(0).h(34).rounded(tk.radius.md).border_r_1().border_b_1()
    .border_color(p.lcdInsetLight).child(
      Button.new(`usage-dock-pool-${acc.id || idx}`).relative().overflow_hidden().size_full()
        .px(isTight ? 6 : 8).py(4).rounded(tk.radius.md).bg(p.lcdBg).border_t_1().border_l_1()
        .border_color(p.lcdInsetDark).hover((s) => s.bg(p.lcdSlotHover)).cursor_pointer()
        .tooltip(tooltipLines.join("\n")).accessibility_label(tooltipLines.join(" · "))
        .on_click((_ev, clickCx) => view.toggleUsageDock(!isExpanded, clickCx))
        .child(ampVfdGlassBg(p)).child(
          v_flex().size_full().justify_between().gap(1).child(
              h_flex().w_full().h(13).items_center().gap(4).child(
                  h_flex().w(12).h(12).flex_none().items_center().justify_center()
                    .child(renderHarnessIcon(icon.icon, icon.tint, 11, t.muted)),
                ).child(
                  etched(
                    div().flex_1().min_w(0).truncate().text_size(9.5).font_semibold()
                      .text_color(p.lcdInkFocus).child(name),
                  ),
                ).child(
                  etched(
                    div().flex_none().text_size(10).font_bold().text_color(pctColor)
                      .child(pct == null ? "—" : `${pct}%`),
                  ),
                ).when(!isCompact && primary === weekCell && Boolean(weekCell.countdown), (el) =>
                  el.child(
                    etched(
                      div().flex_none().text_size(8.5).font_medium().text_color(p.lcdUnitIdle)
                        .child(weekCell.countdown.toUpperCase()),
                    ),
                  ),
                ),
            ).child(
              h_flex().w_full().h(10).items_center().gap(5).when(!hasFive || poolWidth >= 130, (el) => el.child(
                  h_flex().relative().flex_1().min_w(28).h(5).gap(1.5).items_center().children(
                      Array.from({ length: 12 }, (_, segIdx) => {
                        const litSegments =
                          pct == null
                            ? 0
                            : Math.max(
                                pct > 0 ? 1 : 0,
                                Math.round((Math.min(100, pct) / 100) * 12),
                              );
                        return div().flex_1().h_full().rounded(0.5)
                          .bg(segIdx < litSegments ? barColor : p.vfdSegmentOff);
                      }),
                    ).when(pacePct != null, (track) =>
                      track.child(
                        div().absolute().top(-1).bottom(-1).left(`${pacePct}%`).w(1.5)
                          .bg(t.foreground).opacity(0.85),
                      ),
                    ),
                )).when(hasFive, (el) =>
                  el.child(
                    h_flex().flex_none().items_center().gap(3).when(!fiveTime, (row) => row.child(
                        etched(
                          div().flex_none().text_size(8).font_semibold()
                            .text_color(p.lcdUnitIdle).child("5H"),
                        ),
                      )).when(!isCompact || !fiveTime, (row) => row.child(
                        h_flex().flex_none().items_center().gap(1).children(
                            Array.from({ length: 5 }, (_, pipIdx) =>
                              div().w(2).h(6.5).rounded(0.5)
                                .bg(pipIdx < fiveLit ? fiveColor : p.vfdSegmentOff),
                            ),
                          ),
                      )).when(primary !== fiveCell && fiveVal != null && (poolWidth >= 90 || !fiveTime), (row) =>
                        row.child(
                          etched(
                            div().flex_none().text_size(8.5).font_medium().text_color(
                                fiveLow ? t.blocked : fiveMid ? p.lcdPeak : p.lcdUnitFocus,
                              ).child(`${fiveVal}%`),
                          ),
                        ),
                      ).when(Boolean(fiveTime), (row) =>
                        row.child(
                          etched(
                            div().flex_none().text_size(8.5).font_medium().text_color(p.lcdUnitIdle)
                              .child(fiveTime),
                          ),
                        ),
                      ),
                  ),
                ).when(!hasFive && Boolean(creditShort) && !isCompact, (el) =>
                  el.child(
                    etched(
                      div().flex_none().text_size(8.5).font_medium().text_color(p.lcdUnitFocus)
                        .child(creditShort.replace(/\.00\b/u, "")),
                    ),
                  ),
                ),
            ),
        ),
    );
}

export function renderDockEmptyBay(view, { isExpanded, p, t, tk }) {
  return div().flex_1().min_w(0).h(34).rounded(tk.radius.md).border_r_1().border_b_1()
    .border_color(p.lcdInsetLight).child(
      h_flex().id("usage-dock-empty").relative().overflow_hidden().size_full().px(8)
        .items_center().rounded(tk.radius.md).bg(p.lcdBg).border_t_1().border_l_1()
        .border_color(p.lcdInsetDark).hover((s) => s.bg(p.lcdSlotHover)).cursor_pointer()
        .on_click((_ev, clickCx) => view.toggleUsageDock(!isExpanded, clickCx))
        .child(ampVfdGlassBg(p)).child(
          etched(
            div().text_size(10).font_medium()
              .text_color(view.quotaFailed ? t.blocked : p.lcdUnitFocus).child(
                view.quotaFailed
                  ? "QUOTA UNAVAILABLE · CLICK TO INSPECT"
                  : "CHECKING ACCOUNT QUOTAS…",
              ),
          ),
        ),
    );
}

export function renderDockUnavailableBay(view, unavailablePools, { isExpanded, p, t, tk }) {
  return div().flex_none().h(34).rounded(tk.radius.md).border_r_1().border_b_1()
    .border_color(p.lcdInsetLight).child(
      Button.new("usage-dock-na").relative().overflow_hidden().h_full().px(8)
        .rounded(tk.radius.md).bg(p.lcdBg).border_t_1().border_l_1()
        .border_color(p.lcdInsetDark).hover((s) => s.bg(p.lcdSlotHover)).cursor_pointer()
        .tooltip(
          unavailablePools.map((acc) => `${acc.label || acc.provider}: unavailable`).join("\n"),
        ).on_click((_ev, clickCx) => view.toggleUsageDock(!isExpanded, clickCx))
        .child(ampVfdGlassBg(p)).child(
          v_flex().size_full().justify_center().items_center().gap(0.5).child(
              etched(
                div().text_size(8.5).font_semibold().text_color(t.dim).child(
                    unavailablePools.length === 1
                      ? String(
                          unavailablePools[0].label || unavailablePools[0].provider || "N/A",
                        ).split(/\s*·\s*/u)[0]
                          .toUpperCase()
                      : `${unavailablePools.length} OFF`,
                  ),
              ),
            )
            .child(etched(div().text_size(8).font_medium().text_color(p.lcdPeak).child("N/A"))),
        ),
    );
}
