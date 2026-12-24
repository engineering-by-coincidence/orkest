// Winamp agent inspector (open, peek, follow, steer/message, live screen) for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, Toggle, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { run } from "herdr";

import {
  ampPal,
  ampTokens,
  control,
  etched,
  iconButton,
  renderInput,
  renderQuietButton,
} from "./amp-widgets.js";
import { isRemoteTerminal } from "./shared/identity.js";

export { renderNewAgentForm } from "./amp-launch.js";

function renderScreenChildren(view, t) {
  const ar = ampTokens().agentRow || { metaSize: 10 };
  if (view.screenError) {
    return [
      etched(
        div().text_size(ar.metaSize).text_color(t.blocked).child("Couldn’t read terminal output."),
      ),
    ];
  }
  if (view.screenLoading && view.screenLines.length === 0) {
    return [etched(div().text_size(ar.metaSize).text_color(t.muted).child("Reading terminal…"))];
  }
  if (view.screenLines.length === 0) {
    return [etched(div().text_size(ar.metaSize).text_color(t.muted).child("No screen output yet"))];
  }
  return view.screenLines.map((line) =>
    etched(
      div().text_size(ar.metaSize).line_height("14px").text_color(t.foreground)
        .child(line || " "),
    ),
  );
}

export function renderAgentInspector(view, t, row) {
  const p = ampPal(t);
  const tk = ampTokens();
  const ar = tk.agentRow;
  const isRemote = isRemoteTerminal(row);
  const isWorkerRun = row.kind === "run" || (row.runId != null && !row.session);
  const isRemoteRun = isWorkerRun && isRemote;
  const isLocalRun = isWorkerRun && !isRemote;
  const canMessage =
    !isRemoteRun &&
    (isLocalRun
      ? row.runId != null
      : isRemote
        ? Boolean(row.terminal)
        : Boolean(row.session || row.name || row.terminal));
  const isPending = view.peekTerminal === row.terminal && Boolean(row.terminal);
  const useMail = !isRemote && !isLocalRun && (view.mailOnly || !row.terminal);
  let sendLabel = "SEND";
  if (isLocalRun) sendLabel = "STEER";
  else if (useMail) sendLabel = "MAIL";

  const delivery = isLocalRun
    ? "Interrupts the worker run with new guidance and continues."
    : !isRemote && (row.session || row.name)
      ? "Submits to an idle terminal; otherwise delivers via mail (can wake the agent)."
      : "Only sends when the terminal is idle.";

  const action = (id, iconPath, label, tip, onClick, isDisabled = false) =>
    control(id, t).flex().flex_none().items_center().gap(5).h(26)
      .px(view.deckWidth >= 295 ? 8 : 5).rounded(3).text_size(11.5)
      .text_color(isDisabled ? t.dim : t.muted)
      .hover((el) => el.bg(t.hover).text_color(t.foreground)).disabled(isDisabled)
      .tab_stop(!isDisabled).tooltip(tip).accessibility_label(label + " " + row.shortName)
      .on_click(onClick).child(svg(iconPath).size(14))
      .when(view.deckWidth >= 270, (el) => el.child(label));

  const compactActionBtn = (id, label, onClick, opts = {}) =>
    renderQuietButton(id, label, t, onClick, opts).h(ar.actionHeight).px(8)
      .text_size(ar.badgeSize);

  return v_flex().w_full().px(tk.row.pxPanel).pb(5).gap(5).border_t_1().border_color(t.border)
    .pt(4).when(!view.composing, (container) =>
      container.child(
        h_flex().w_full().items_center().gap(3).when(Boolean(row.terminal), (el) =>
            el.children([
              action(
                "act-open",
                "mods/ork-amp/pop-out.svg",
                "Open",
                "Open session (Enter)",
                () => view.focusSession(row.terminal),
              ),
              div().w(1).h(12).bg(t.border),
              action(
                "act-peek",
                "mods/ork-amp/eye.svg",
                "Peek",
                isPending ? "Opening…" : "Preview live terminal (P)",
                (_ev, cx) => view.openPeek(row, cx),
                Boolean(view.peekTerminal),
              ),
              div().w(1).h(12).bg(t.border),
            ]),
          ).when(row.runId != null && !row.terminal, (el) =>
            el.child(
              compactActionBtn("act-follow", "FOLLOW", (_ev, cx) => {
                view.followRun(row);
                cx.notify();
              }).tooltip(`Watch run ${row.runId} in a terminal`),
            ),
          ).when(canMessage, (el) =>
            el.child(
              action(
                "compose",
                "frame/welcome/messages.svg",
                isLocalRun ? "Steer" : "Message",
                (isLocalRun ? "Steer " : "Message ") + row.shortName,
                (_ev, cx) => {
                  view.composing = true;
                  view.moreActions = false;
                  cx.notify();
                  view.inboxInput.focus();
                },
              ),
            ),
          ).child(div().flex_1()).child(
            iconButton(
              "more-actions",
              "ork-amp/more",
              view.moreActions ? "Close more actions" : "More actions",
              t,
              (_ev, cx) => {
                view.moreActions = !view.moreActions;
                cx.notify();
              },
            ).size(ar.actionHeight)
              .when(view.moreActions, (btn) => btn.bg(t.hover).text_color(t.accent)),
          ),
      ),
    ).when(view.moreActions && !view.composing, (el) =>
      el.child(
        v_flex().w_full().pt(6).gap(5).border_t_1().border_color(p.rowSubtleBorder)
          .when(Boolean(row.terminal), (col) =>
            col.child(
              h_flex().w_full().items_center().gap(5).child(
                  compactActionBtn(
                    "act-screen",
                    view.showScreen ? "HIDE SCREEN" : "SCREEN",
                    (_e, cx) => view.toggleScreen(cx),
                  ).flex_1().tooltip("Show or hide recent terminal output (S)"),
                ).child(
                  compactActionBtn(
                    "act-keep-park",
                    row.hasPane ? "PARK" : "KEEP",
                    () =>
                      run(row.hasPane ? "terminal.park" : "terminal.keep", {
                        terminal: row.terminal,
                      }),
                  ).flex_1().tooltip(
                      row.hasPane
                        ? "Hide the pane and keep it running"
                        : "Give this terminal a pane",
                    ),
                ),
            ),
          ).child(
            compactActionBtn("copy-name", "COPY AGENT NAME", (_e, cx) => {
              cx.write_to_clipboard(row.fullName);
              view.setBanner("Name copied", "done");
              view.moreActions = false;
              cx.notify();
            }).w_full().tooltip(`Copy ${row.fullName}`),
          ),
      ),
    ).when(
      view.showScreen && view.screenTerminal === row.terminal && Boolean(row.terminal),
      (el) =>
        el.child(
          v_flex().w_full().max_h(140).p(6).rounded(tk.radius.md).border_1()
            .border_color(p.vfdCellBorder).bg(p.lcdBg).overflow_y_scrollbar()
            .children(renderScreenChildren(view, t)),
        ),
    ).when(view.composing, (el) =>
      el.child(
        v_flex().w_full().pt(6).gap(5).border_t_1().border_color(p.rowSubtleBorder).child(
            h_flex().w_full().h(20).items_center().justify_between().gap(6).child(
                etched(
                  div().flex_1().min_w(0).truncate().text_size(ar.badgeSize).font_semibold()
                    .text_color(t.muted)
                    .child(`TO ${String(row.shortName || "").toUpperCase()}`)
                    .tooltip(row.fullName),
                ),
              ).child(
                compactActionBtn("cancel-message", "CANCEL", (_ev, cx) => {
                  view.composing = false;
                  view.focusHandle.focus();
                  cx.notify();
                }).h(20).px(6),
              ),
          ).child(
            h_flex().w_full().items_center().gap(5).child(
                renderInput(view, view.inboxInput, t).h(24).text_size(ar.taskSize)
                  .accessibility_label("Message to " + row.shortName),
              ).child(
                compactActionBtn(
                  "act-send",
                  view.isSending ? "SENDING…" : sendLabel,
                  (_ev, cx) => view.sendAgentMessage(cx),
                  { primary: true, disabled: view.isSending || !view.inboxInput.value().trim() },
                ).h(24),
              ),
          )
          .when(!isRemote && !isLocalRun && Boolean(row.terminal && (row.session || row.name)), (line) =>
            line.child(
              div().w_full().h(20).flex_none()
                .tooltip(useMail ? "Sends via mail only (may wake the agent)." : delivery)
                .child(
                  Toggle.new("mail-only").pressed(view.mailOnly).tab_stop(true).cursor_pointer()
                    .flex().w_full().h(20).px(2).items_center().justify_start().gap(6)
                    .rounded(tk.radius.md).text_color(view.mailOnly ? t.accent : t.muted)
                    .text_size(ar.badgeSize)
                    .focus((style) => style.border_1().border_color(t.accent))
                    .hover((style) => style.bg(t.hover).text_color(t.foreground))
                    .on_change((next, cx) => {
                      view.mailOnly = next;
                      cx.notify();
                    }).accessibility_label("Mail only").child(
                      div().size(12).flex_none().rounded(tk.radius.md).border_1()
                        .border_color(view.mailOnly ? t.accent : p.switchBorder)
                        .bg(view.mailOnly ? `${t.accent}22` : p.lcdBg).flex().items_center()
                        .justify_center().text_size(8.5).font_bold().text_color(t.accent)
                        .child(view.mailOnly ? "✓" : ""),
                    ).child(etched(div().font_semibold().child("MAIL ONLY"))),
                ),
            ),
          ),
      ),
    );
}
