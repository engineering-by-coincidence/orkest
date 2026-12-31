// Winamp agent card rendering with continuous sub-agent tree rails and inspector drawer for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { settings } from "herdr";

import {
  renderExpandedSpecBar,
  renderMetadata,
  snoozeButton,
} from "./amp-card-parts.js";
import { renderAgentInspector } from "./amp-inspector.js";
import {
  agentLabel,
  ampPal,
  ampTokens,
  control,
  drawer,
  etched,
  renderDisclosureChevron,
  renderHarnessIcon,
} from "./amp-widgets.js";
import { ampTreeLines, applyListRow } from "./shared/amp-ui.js";
import {
  agentAge,
  formatResetCountdown,
  repoBasename,
  statusLabel,
} from "./shared/identity.js";
import { agentDetails } from "./shared/model.js";

export function renderInboxItem(view, t, item, isSelected) {
  const isSnoozed = item.until > Date.now();
  const isEvent = Boolean(item.eventKey);
  const isNested = Boolean(item.nested);
  const isSubAgent = Boolean(item.isSubAgent);
  const subAgents = Array.isArray(item.subAgents) ? item.subAgents : [];
  const repo = repoBasename(item.cwd);
  let report = item.activity;
  if (item.status === "blocked" && !item.update) {
    let next = "Review session";
    if (item.attention?.startsWith("Permission needed")) next = "Review request";
    if (item.attention?.startsWith("Question")) next = "Reply in session";
    if (item.attention?.startsWith("Sign-in required")) next = "Sign in";
    report = [item.attention || "Reason unavailable", item.terminal && next].filter(Boolean)
      .join(" · ");
  }
  const location = [...new Set([repo].filter(Boolean))];
  const model = item.modelShort || item.model || item.harness;
  const details = isSelected ? agentDetails(item) : [];
  const branch = isSelected && item.branch;
  const context = [...new Set([...location, model, ...details, branch].filter(Boolean))].join(" · ");
  const timing = isSnoozed ? null : agentAge(item);
  const age = isSnoozed ? formatResetCountdown(item.until) : timing.statusAge;
  const ageTooltip = isSnoozed ? "Time until restored" : timing.detail || "Status duration";
  const isTight = view.deckWidth < 330;
  const shouldShowStatus =
    isSnoozed || isSubAgent || subAgents.length > 0 || view.allSpaces || item.waits || item.status === "blocked";
  const isCompact = !isSelected && item.status !== "blocked";
  const nameKey = String(item.shortName || "").toLowerCase();
  const taskKey = String(item.task || "").toLowerCase();
  const modelKey = String(model || "").toLowerCase();
  const redundantSubTask =
    isNested &&
    !isSelected &&
    Boolean(taskKey) &&
    ((nameKey && taskKey.startsWith(nameKey)) || (modelKey && taskKey.startsWith(modelKey)));
  const shouldShowTaskLine = Boolean(
    item.task &&
      item.task !== report &&
      item.task !== context &&
      !redundantSubTask &&
      taskKey !== repo.toLowerCase() &&
      (!isCompact || !report),
  );
  const metaModel =
    isNested && !isSelected && nameKey && modelKey && modelKey.startsWith(nameKey)
      ? item.harness && item.harness.toLowerCase() !== nameKey
        ? item.harness
        : ""
      : model;
  const shouldShowMetadata = Boolean(
    context && (isSelected || (!shouldShowTaskLine && !report && !item.update) || isSubAgent || isEvent),
  );
  const status = item.status === "blocked" ? "Needs you" : item.waits ? "Waiting" : statusLabel(item.status);
  const updateColor = item.status === "blocked" ? t.blocked : t.muted;
  const statusColor = item.status === "blocked" ? t.blocked : item.waits ? t.accent : t.muted;
  const p = ampPal(t);
  let railColor = isEvent ? t[item.status] : null;
  if (item.current) railColor = p.lcdPhosphorDim;
  if (isSelected) railColor = t.accent;
  if (item.status === "blocked") railColor = t.blocked;

  const rowInner = applyListRow(v_flex(), p, {
    active: isSelected,
    highlighted: Boolean(item.current),
    bg: isSubAgent ? t.canvas : p.cardBg,
    railColor,
  });

  const tk = ampTokens();
  const ar = tk.agentRow;
  const treeLines = isNested && Array.isArray(item.treeLines) ? item.treeLines : [];
  const iconSlotSize = isNested ? 14 : ar.iconSlot;
  const iconDrawSize = isNested ? 12 : ar.iconSlot;
  const iconGapSize = isNested ? 6 : ar.iconGap;
  const treeLeadPx = isNested ? 7 : 0;
  const treeStepPx = 13;
  const treeBlockWidth = isNested
    ? treeLeadPx + 9 + Math.max(0, treeLines.length - 1) * treeStepPx + iconGapSize
    : 0;
  const contentInset = treeBlockWidth + iconSlotSize + iconGapSize;

  const subWorking = subAgents.filter((s) => s.status === "working").length;
  const subBlocked = subAgents.filter((s) => s.status === "blocked").length;
  const subChipColor = subBlocked > 0 ? t.blocked : subWorking > 0 ? p.lcdPhosphor : t.dim;
  const subChipBorder =
    subBlocked > 0 ? t.blocked : subWorking > 0 ? p.vfdCellBorder : p.countBorder;
  const subCountNote = `${subAgents.length} sub-agent${subAgents.length === 1 ? "" : "s"}`;
  const subWorkNote = subWorking ? ` (${subWorking} working)` : "";
  const subBlockNote = subBlocked ? ` (${subBlocked} needs you)` : "";
  const subFoldNote = item.helpersForced
    ? ""
    : item.helpersFolded
      ? " · Click to expand"
      : " · Click to collapse";
  const subChipTip = `${subCountNote}${subWorkNote}${subBlockNote}${subFoldNote}`;

  const subTagText = !isNested && item.parentName ? `SUB · ${item.parentName.toUpperCase()}` : "SUB";
  const subTagTip = item.parentName ? `Sub-agent of ${item.parentName.toUpperCase()}` : "Sub-agent";
  const subBadgeEl = isSubAgent
    ? etched(
        div().flex_none().px(4).py(0.5).rounded(tk.radius.sm).bg(p.countBg).border_1()
          .border_color(p.countBorder).text_size(8.5).font_semibold().text_color(p.lcdUnitFocus)
          .tooltip(subTagTip).child(subTagText),
      )
    : null;

  const treeOverlay = isNested
    ? ampTreeLines(treeLines, tk.row.pxPanel + treeLeadPx, t.border, 16, treeStepPx)
    : null;

  const card = v_flex().relative().w_full().px(tk.row.pxPanel)
    .pt(isNested ? 5.5 : isCompact ? 6 : 8)
    .pb(isSelected ? 6 : isNested ? 5.5 : isCompact ? 6 : 8).gap(isNested ? 2 : 3)
    .id(`inbox-${item.id}`).when(Boolean(treeOverlay), (el) => el.child(treeOverlay))
    .when(!isSnoozed, (c) =>
      c.tooltip(isSelected ? "Hide actions" : "Show actions and details").cursor_pointer()
        .when(!isSelected, (el) => el.hover((style) => style.bg(t.hover)))
        .on_click((_ev, cx) => {
          view.selectAgent(isSelected ? null : item);
          cx.notify();
        }),
    ).child(
      h_flex().w_full().items_center().gap(iconGapSize)
        .when(isNested, (el) => el.child(div().flex_none().w(treeBlockWidth - iconGapSize).h(1)))
        .child(
          h_flex().w(iconSlotSize).h(iconSlotSize).flex_none().items_center().justify_center()
            .child(renderHarnessIcon(item.icon, item.iconTint, iconDrawSize, t.muted)),
        ).child(
          control("session-" + item.id, t).flex_initial().min_w(0).rounded(2).flex()
            .items_center().gap(4).accessibility_label(
              (item.terminal ? "Open session for " : "Details for ") +
                item.shortName +
                (isSubAgent
                  ? item.parentName
                    ? ` · Sub-agent of ${item.parentName}`
                    : " · Sub-agent"
                  : "") +
                (item.current ? " · Current" : "") +
                " · " +
                status,
            ).tooltip(
              [item.fullName, isSubAgent && subTagTip, item.terminal && "Open session"]
                .filter(Boolean).join(" · "),
            ).on_click((_ev, cx) => {
              cx.stop_propagation();
              if (item.terminal) view.focusSession(item.terminal);
              else {
                view.selectAgent(item);
                cx.notify();
              }
            }).child(
              etched(
                div().min_w(0).truncate().text_size(isNested ? ar.taskSize : ar.nameSize + 1)
                  .when(isNested, (el) =>
                    el.font_semibold()
                      .text_color(item.current || isSelected ? t.foreground : t.muted),
                  ).when(!isNested, (el) => el.font_bold().text_color(t.foreground))
                  .child(String(item.shortName || "").toUpperCase()),
              ),
            ),
        ).when(!isNested && subAgents.length > 0, (el) =>
          el.child(
            control(`helpers-toggle-${item.id}`, t).flex().flex_none().h(16).px(4.5).gap(3)
              .items_center().rounded(tk.radius.sm).bg(p.countBg).border_1()
              .border_color(subChipBorder).hover((s) => s.border_color(p.rowHoverBorder))
              .tooltip(subChipTip).on_mouse_down("left", (_ev, cx) => cx.stop_propagation())
              .on_click((_ev, cx) => {
                cx.stop_propagation();
                if (!item.helpersForced) view.toggleHelpers(item.id, cx);
              }).child(
                renderDisclosureChevron(
                  view,
                  `helpers-chevron-${item.id}`,
                  !item.helpersFolded,
                  subChipColor,
                  9,
                ),
              ).child(
                etched(
                  div().text_size(8.5).font_semibold().text_color(subChipColor)
                    .child(`${subAgents.length} SUB`),
                ),
              ),
          ),
        ).child(div().flex_1()).when(shouldShowStatus, (el) =>
          el.child(agentLabel(status, statusColor)),
        ).when(
          Boolean(age && (!shouldShowStatus || !isTight || isSnoozed || item.status === "idle")),
          (el) => el.child(agentLabel(age, t.muted, true).tooltip(ageTooltip)),
        ).when(!isSnoozed, (el) =>
          el.child(
            control(`details-${item.id}`, t).w(18).h(20).mr(-2).flex_none().flex()
              .items_center().justify_center().rounded(2)
              .accessibility_label(`${isSelected ? "Hide" : "Show"} details for ${item.shortName}`)
              .tooltip(isSelected ? "Hide actions" : "Show actions and details")
              .hover((style) => style.bg(t.selected))
              .on_mouse_down("left", (_ev, cx) => cx.stop_propagation()).on_click((_ev, cx) => {
                cx.stop_propagation();
                view.selectAgent(isSelected ? null : item);
                cx.notify();
              }).child(
                renderDisclosureChevron(
                  view,
                  `card-chevron-${item.id}`,
                  isSelected,
                  isSelected ? t.accent : t.dim,
                  11,
                ),
              ),
          ),
        ),
    ).children(
      [...new Set([report, shouldShowTaskLine && item.task, item.update].filter(Boolean))].map((line) =>
        div().w_full().pl(contentInset).text_size(isSelected ? 13 : 12)
          .when(isSelected, (el) => el.font_medium()).line_height(isSelected ? "17px" : "16px")
          .text_color(line === item.update ? updateColor : (report && line !== report) || isNested ? t.muted : t.foreground)
          .tooltip(line).when(isCompact, (text) => text.truncate())
          .when(!isCompact, (text) => text.whitespace_normal()).child(line),
      ),
    ).when(shouldShowMetadata || isEvent || Boolean(subBadgeEl), (el) =>
      el.child(
        h_flex().w_full().pl(contentInset).items_center().gap(isTight ? 4 : 6)
          .mt(isNested ? 0 : 1).when(Boolean(subBadgeEl), (line) => line.child(subBadgeEl))
          .child(
            shouldShowMetadata
              ? renderMetadata(t, location, metaModel, context, isTight)
              : div().flex_1(),
          ).when(isEvent, (line) => line.child(snoozeButton(view, item, isSnoozed, t))),
      ),
    ).when(
      isSelected &&
        view.moreActions &&
        !view.composing &&
        Boolean(details.length || timing?.lifetimeDetail || branch),
      (el) =>
        el.child(
          renderExpandedSpecBar(
            { branch, contentInset, details, isSelected, isSnoozed, timing },
            p,
            tk,
            ar,
          ),
        ),
    );

  return rowInner.child(card).child(
    drawer(view, "actions-" + item.key, isSelected ? view.inspectorHeight || 36 : 0).when(
      isSelected,
      (el) =>
        el.child(
          renderAgentInspector(view, t, item).flex_none().on_size_change(({ height }, cx) => {
              const next = Math.ceil(height / (Number(settings().zoom) || 1));
              if (!(next > 0) || next === view.inspectorHeight) return;
              view.inspectorHeight = next;
              cx.notify();
            }),
        ),
    ),
  );
}
