// Winamp inbox sections, search/scope/status filter controls, and agent list rendering for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, Input, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { settings, spaces } from "herdr";

import { renderDeskAction } from "./shared/coordination.js";
import { renderInboxItem } from "./amp-card.js";
import { renderNewAgentForm } from "./amp-inspector.js";
import {
  ampPal,
  ampTokens,
  choice,
  control,
  drawer,
  etched,
  GUTTER,
  monoFontFamily,
  renderDisclosureChevron,
  renderInput,
  TYPE,
} from "./amp-widgets.js";
import { ampCountBadge, ampGrooves, applySectionBand } from "./shared/amp-ui.js";

export { buildAmpInboxModel } from "./amp-inbox-model.js";

function sectionToggle(view, t, section, isFirst = false) {
  const p = ampPal(t);
  const { id, title, items, visibleItems, subAgentCount = 0, open, colorToken } = section;
  const isSpaceGroup = id.startsWith("space-");
  const chipColor =
    isSpaceGroup && colorToken
      ? /^#[0-9a-f]{6}$/iu.test(colorToken)
        ? colorToken
        : t[colorToken] || t.accent
      : null;
  const countNote =
    subAgentCount > 0 ? `${items.length} · ${subAgentCount} sub-agents` : `${items.length}`;
  const label = (open ? "Collapse " : "Expand ") + title + " (" + countNote + ")";
  return applySectionBand(control("group-" + id, t).flex().mt(isFirst ? 0 : 8), p, {
    px: GUTTER,
    interactive: true,
  }).accessibility_label(label).tooltip(label)
    .on_click((_ev, cx) => view.toggleGroup(section, cx))
    .child(renderDisclosureChevron(view, `grp-chevron-${id}`, open, t.dim, 11))
    .when(Boolean(chipColor), (el) =>
      el.child(div().size(6).flex_none().rounded(1.5).bg(chipColor)),
    ).child(
      etched(
        div().flex_none().text_size(ampTokens().type.badge).font_semibold()
          .text_color(id === "waiting" ? t.blocked : p.sectionLabel)
          .child(isSpaceGroup ? title : title.toUpperCase()),
      ),
    ).child(ampGrooves(p, 4))
    .when(!open && (visibleItems || items).some((item) => item.current), (el) =>
      el.child(
        etched(div().text_size(ampTokens().type.section).text_color(t.accent).child("CURRENT")),
      ),
    ).child(
      ampCountBadge(
        items.length,
        id === "waiting" ? t.blocked : p.lcdUnitFocus,
        p,
        monoFontFamily(),
      ),
    );
}

function renderMonitorControls(view, t, inbox) {
  if (view.showMission) {
    return renderNewAgentForm(view, t).px(GUTTER).py(7).border_b_1().border_color(t.border);
  }
  const p = ampPal(t);
  const list = spaces();
  const activeSp = view.activeSpace();
  const isSearchFocused = view.focusedInput === view.agentSearch;
  const hasQuery = Boolean(view.agentSearch.value());
  const isAttnOn = view.statusFilter === "blocked";
  const isWorkOn = view.statusFilter === "working";
  const blockedCount = inbox?.totalBlocked || 0;
  const isNarrow = view.deckWidth > 0 && view.deckWidth < 310;

  const inlineFilterSwitch = (id, key, label, isOn, activeColor, dotColor, tooltip) =>
    control(`filter-${id}`, t).flex_none().flex().items_center().h(18).px(isNarrow ? 4 : 5)
      .gap(3.5).rounded(1.5).bg(isOn ? (p.filterOnBg?.[key] || p.lcdSlotHover) : "#00000000")
      .text_size(9).font_semibold().text_color(isOn ? activeColor : t.muted).hover((s) =>
        s.bg(isOn ? (p.filterOnHoverBg?.[key] || p.lcdSlotHover) : p.lcdSlotHover)
          .text_color(isOn ? activeColor : p.lcdInkFocus),
      ).tooltip(tooltip).accessibility_label(`${tooltip}${isOn ? " (active)" : ""}`)
      .on_click((_ev, cx) => {
        view.statusFilter = view.statusFilter === key ? "" : key;
        view.menu = "";
        view.selectAgent(null);
        cx.notify();
      }).child(div().size(5).flex_none().rounded_full().bg(isOn ? activeColor : dotColor))
      .child(etched(div().child(label)));

  return v_flex().w_full().flex_none().px(GUTTER).py(7).child(
      drawer(
        view,
        "space-picker-drawer",
        view.menu === "space" ? view.menuHeight || null : 0,
        view.menu === "space",
      ).when(view.menu === "space" || Boolean(view.menuClosing), (el) =>
        el.child(
          v_flex().w_full().flex_none().p(4).gap(2).rounded(2).bg(p.cardBg).border_1()
            .border_color(p.cardBorder).on_size_change(({ height }, sizeCx) => {
              const zoom = Number(settings().zoom) || 1;
              const next = Math.ceil(height / zoom);
              if (next > 0 && next !== view.menuHeight) {
                view.menuHeight = next;
                sizeCx.notify();
              }
            }).children(
              [
                ["", activeSp ? `Active (${activeSp.name})` : "Active space"],
                ["all", "All spaces (grouped)"],
                ...list.map((space) => [space.id, space.name]),
              ].map(([id, title]) =>
                choice(
                  t,
                  "scope-" + (id || "current"),
                  title,
                  (cx) => view.chooseScope(id, cx),
                  id === (view.allSpaces ? "all" : view.scopeId),
                ).h(ampTokens().control.compactHeight).rounded(2).text_size(11),
              ),
            ),
        ),
      ),
    ).child(
      h_flex().w_full().flex_none().items_center().gap(isNarrow ? 5 : 7).child(
          h_flex().flex_1().min_w(0).h(27).px(6).items_center().rounded(3).border_1()
            .border_color(isSearchFocused ? t.accent : t.border).bg(p.lcdBg)
            .child(svg("mods/workspace-chrome/search.svg").size(13).flex_none().text_color(t.muted))
            .child(
              Input.new(view.agentSearch).flex_1().min_w(0).h(ampTokens().control.compactHeight)
                .px(4).py(3).bg("#00000000").font_family(monoFontFamily())
                .text_color(p.lcdInkFocus).text_size(11).accessibility_label("Search agents"),
            ).when(hasQuery, (el) =>
              el.child(
                control("clear-search", t).size(18).flex_none().flex().items_center()
                  .justify_center().rounded(1.5).text_color(p.lcdUnitIdle)
                  .hover((s) => s.bg(p.lcdSlotHover).text_color(p.lcdInkFocus))
                  .tooltip("Clear search").accessibility_label("Clear search")
                  .on_click((_ev, cx) => {
                    view.agentSearch.set_value("");
                    cx.notify();
                  }).child(svg("mods/workspace-chrome/x.svg").size(10)),
              ),
            ),
        ).child(
          control("scope-toggle-all", t).flex_none().flex().items_center().h(27)
            .px(isNarrow ? 5 : 7).gap(5).rounded(2).border_1()
            .border_color(view.allSpaces ? p.rowActiveBorder : p.switchBorder)
            .bg(view.allSpaces ? p.switchOnBg : p.switchBg).text_size(9.5).font_semibold()
            .text_color(view.allSpaces ? t.foreground : t.muted)
            .hover((s) => s.bg(t.hover).text_color(t.foreground).border_color(p.rowHoverBorder))
            .tooltip(
              view.allSpaces
                ? "Showing all spaces (grouped by space) · click for active space"
                : "Show agents across all spaces",
            ).accessibility_label(view.allSpaces ? "All spaces (active)" : "Show all spaces")
            .on_click((_ev, cx) => view.chooseScope(view.allSpaces ? "" : "all", cx)).child(
              div().size(4.5).flex_none().rounded_full().bg(view.allSpaces ? t.accent : p.ledOff),
            ).child(etched(div().child("ALL"))),
        ).child(
          h_flex().flex_none().items_center().h(27).px(2).rounded(3).border_1()
            .border_color(p.switchBorder).bg(p.switchBg).child(
              inlineFilterSwitch(
                "attn",
                "blocked",
                blockedCount > 0 ? `ATTN ${blockedCount}` : "ATTN",
                isAttnOn,
                t.blocked,
                blockedCount > 0 ? t.blocked : p.lcdUnitFocus,
                "Filter: Needs your attention",
              ),
            ).child(div().w(1).h(14).flex_none().bg(t.border)).child(
              inlineFilterSwitch(
                "work",
                "working",
                "WORK",
                isWorkOn,
                p.lcdPhosphor,
                p.lcdUnitFocus,
                "Filter: Working agents",
              ),
            ),
        ),
    ).when(Boolean(view.statusFilter && !isAttnOn && !isWorkOn), (el) =>
      el.child(
        choice(t, "clear-status", `Clear status filter (${view.statusFilter})`, (cx) => {
          view.statusFilter = "";
          view.selectAgent(null);
          cx.notify();
        }).h(ampTokens().control.compactHeight).rounded(2).text_size(10.5),
      ),
    );
}

export function renderInbox(view, t, inbox) {
  if (view.deskAction) {
    return renderDeskAction(view, t, inbox, { GUTTER, TYPE, control, renderInput, renderInboxItem, renderNewAgentForm });
  }
  const selected = view.inboxSelection(inbox);
  return v_flex().flex_1().min_h(0).w_full().child(
      renderMonitorControls(view, t, inbox).when(
        view.showMission || view.menu === "space",
        (el) => el.max_h(Math.max(120, view.deckHeight * 0.55)).overflow_y_scrollbar(),
      ),
    ).child(
      v_flex().flex_1().min_h(0).overflow_y_scrollbar().track_scroll(view.agentScroll).pb(8)
        .when(inbox.sections.length === 0, (el) =>
          el.child(
            div().px(GUTTER).py(14).text_size(TYPE.body).text_color(t.muted)
              .child("No matching agents"),
          ),
        ).children(
          inbox.sections.flatMap((section, sectionIndex) => {
            const header = sectionToggle(view, t, section, sectionIndex === 0);
            if (!section.open && !view.sectionClosing.has(section.id)) return [header];
            const items = section.visibleItems || section.items;
            const rows = items.map((item) =>
              drawer(
                view,
                `section-${section.id}-${item.id}`,
                section.open ? null : 0,
                section.open,
              ).child(renderInboxItem(view, t, item, selected?.key === item.key)),
            );
            return [header, ...rows];
          }),
        ),
    );
}
