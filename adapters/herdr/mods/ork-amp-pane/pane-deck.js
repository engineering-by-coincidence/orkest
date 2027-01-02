// Full (54px) and Expanded (104px) Winamp pane-header decks for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, v_flex } from "gpui-base";
import { Background, div, svg } from "gpui-kit";
import { run } from "herdr";
import { helperDestinations } from "./shared/navigation.js";

import {
  appendZoomPill,
  botIconPath,
  faceplateGrooves,
  ledDot,
  renderEffortBadge,
  renderUsageBay,
} from "./pane-widgets.js";
import { AMP_FULL_RECT, ampPaintPath } from "./shared/amp-ui.js";
import { EXPANDED_VIS_W, lcdClock, lcdTransport, vfdCutout } from "./vfd.js";
import { lcdVisualizer } from "./vis-meters.js";

export { renderShadedPaneDeck } from "./pane-shade.js";

export function renderFullOrExpandedPaneDeck(view, ctx) {
  const {
    agentFaceSeed, allPanes, available, botTint, captionText, clockDisplay, displayName, displayTaskText,
    effort, etched, expanded, identity, isShowUsage, lcdInk, links, model, monoFont, p, paneId, paneInfo,
    progIcon, rawAgentName, reading, repo, repoDisplay, showClock, showGrooves, st, state, stateColor,
    t, task, toggleStatusBay, visMode, waits, width,
  } = ctx;

  return v_flex().id(`pane-head-${paneId}`).relative().size_full().font_family(monoFont)
    .px(width < 420 ? 7 : 9).pt(2).pb(3).justify_between().gap(1.5).border_t_2()
    .border_color(paneInfo.focused ? t.accent : p.switchBorder).child(
      ampPaintPath(
        AMP_FULL_RECT,
        Background.linear_gradient(
          180,
          paneInfo.focused ? p.shadeFocusTop : p.faceIdleTop,
          paneInfo.focused ? p.faceFocusBot : p.faceIdleBot,
        ),
      ).absolute().top(0).left(0).size_full(),
    ).child(
      div().absolute().top(0).left(0).right(0).h(1)
        .bg(paneInfo.focused ? p.sheenFocus : p.sheenIdle),
    ).on_size_change(({ width: nextW }, sizeCx) => {
      if (Math.abs(nextW - view.barWidth) < 4) return;
      view.barWidth = nextW;
      sizeCx.notify();
    }).on_click(() => run("pane.focus", { pane: paneId })).child(
      h_flex().w_full().h(19).items_center().gap(6).child(
          h_flex().flex_initial().min_w(0).h(19).items_center().gap(12).child(
              h_flex().flex_initial().min_w(0).overflow_hidden().items_center().gap(5).child(
                  h_flex().id(`ph-bot-${paneId}`).flex_initial().min_w(0).h(19).pr(2).gap(5)
                    .items_center().rounded(2).cursor_pointer().tooltip(
                      rawAgentName
                        ? `${rawAgentName} · click to copy`
                        : `${displayName} · click to copy`,
                    ).on_mouse_down("left", (_e, clickCx) => clickCx.stop_propagation())
                    .on_click((_e, clickCx) => {
                      clickCx.stop_propagation();
                      clickCx.write_to_clipboard(rawAgentName || displayName);
                      view.isCopied = true;
                      view.copyTimer?.cancel?.();
                      view.copyTimer = clickCx.timer.after(1200, (timerCx) => {
                        view.isCopied = false;
                        timerCx.notify();
                      });
                      clickCx.notify();
                    }).child(svg(botIconPath(st)).size(13.5).flex_none().text_color(botTint))
                    .child(
                      etched(
                        div().min_w(0).font_bold().text_size(11)
                          .text_color(paneInfo.focused ? t.foreground : t.muted)
                          .max_w(Math.min(148, Math.max(48, available * 0.26))).truncate()
                          .child(view.isCopied ? "COPIED" : displayName.toUpperCase()),
                      ),
                    ),
                ),
            ).when(identity.orchestrated || (available >= 300 && Boolean(model || progIcon)), (el) =>
              el.child(
                h_flex().flex_initial().min_w(0).overflow_hidden().items_center().gap(5)
                  .tooltip([identity.description || model, effort].filter(Boolean).join(" · "))
                  .when(Boolean(progIcon), (inner) =>
                    inner.child(div().flex_none().opacity(0.85).child(progIcon)),
                  ).when(Boolean(model), (inner) =>
                    inner.child(
                      etched(
                        div().min_w(0).truncate().max_w(available * 0.3).font_medium()
                          .text_size(10.5).text_color(paneInfo.focused ? t.muted : t.dim)
                          .child(model.toUpperCase()),
                      ),
                    ),
                  ),
              ),
            ).when(available >= 300 && Boolean(effort), (el) =>
              el.child(renderEffortBadge(identity.effortLevel, effort, p, monoFont, t, available < 390)),
            ),
        ).when(showGrooves, (el) => el.child(faceplateGrooves(paneId, paneInfo.focused, p)))
        .when(!showGrooves, (el) => el.child(div().flex_1()))
        .when(available >= 500 && Boolean(repo) && task !== repo, (el) =>
          el.child(
            Button.new(`ph-repo-${paneId}`).tab_stop(true).flex_none().flex().items_center()
              .h(18).px(4).gap(4).rounded(2).text_color(paneInfo.focused ? t.muted : t.dim)
              .hover((s) => s.text_color(t.foreground))
              .focus((s) => s.border_1().border_color(t.accent).text_color(t.foreground))
              .tooltip(paneInfo.cwd ? `${repo}\n${paneInfo.cwd}` : repo).accessibility_label(
                `Repository: ${repo}${paneInfo.cwd ? ` (${paneInfo.cwd})` : ""}`,
              ).on_mouse_down("left", (_e, clickCx) => clickCx.stop_propagation())
              .on_click((_e, clickCx) => {
                clickCx.stop_propagation();
                run("pane.focus", { pane: paneId });
              }).child(
                svg("mods/workspace-chrome/git-branch.svg").size(11).flex_none().text_color(t.dim),
              )
              .child(etched(div().flex_none().text_size(10.5).font_medium().child(repoDisplay))),
          ),
        ).when(paneInfo.zoomed && width >= 350, (el) =>
          appendZoomPill(el, paneId, paneInfo, allPanes, t),
        ).when(available >= 135, (el) =>
          el.child(
            h_flex().flex_none().h(17).px(4).gap(5).items_center().text_size(10).font_semibold()
              .text_color(
                st === "idle"
                  ? t.dim
                  : st === "working" && !waits
                    ? paneInfo.focused
                      ? p.lcdPhosphor
                      : p.lcdPhosphorDim
                    : stateColor,
              ).tooltip(state).child(
                ledDot(
                  st === "idle" ? p.ledOff : st === "working" && !waits ? p.lcdPhosphor : stateColor,
                  st === "blocked",
                ),
              ).accessibility_label(state)
              .when(st === "blocked" && available < 205, (line) => line.child(div().child("!")))
              .when(available >= 205, (line) => line.child(etched(div().child(state)))),
          ),
        ),
    ).child(
      h_flex().w_full().when(expanded, (el) => el.flex_1().min_h(0).mt(2))
        .when(!expanded, (el) => el.h(25)).items_center().gap(5).child(
          vfdCutout(
            paneInfo.focused,
            p,
            (bay) =>
              expanded
                ? bay.px(7).py(6).items_center().justify_center().child(
                      v_flex().w(EXPANDED_VIS_W).h_full().justify_between().child(
                          h_flex().w_full().items_center().justify_between()
                            .child(lcdTransport(paneId, st, paneInfo.focused, p, t))
                            .when(showClock, (el) =>
                              el.child(
                                lcdClock(
                                  clockDisplay,
                                  st,
                                  paneInfo.focused,
                                  p,
                                  t,
                                  view.flashLabel,
                                  view.flashFrame,
                                  view.flashSeed,
                                ),
                              ),
                            ),
                        ).child(
                          lcdVisualizer(
                            paneId,
                            visMode,
                            st,
                            paneInfo.focused,
                            view.levels,
                            view.peaks,
                            view.history,
                            view.tick,
                            p,
                            t,
                            (c) => view.cycleVisualizer(c, paneId),
                            view.visMorphFrame,
                            view.visMorphSeed,
                            true,
                            agentFaceSeed,
                          ),
                        ),
                    )
                : bay.pl(6.5).pr(5.5).items_center().justify_center().child(
                      h_flex().items_center().gap(6).child(
                          lcdVisualizer(
                            paneId,
                            visMode,
                            st,
                            paneInfo.focused,
                            view.levels,
                            view.peaks,
                            view.history,
                            view.tick,
                            p,
                            t,
                            (c) => view.cycleVisualizer(c, paneId),
                            view.visMorphFrame,
                            view.visMorphSeed,
                            false,
                            agentFaceSeed,
                          ),
                        ).child(lcdTransport(paneId, st, paneInfo.focused, p, t))
                        .when(showClock, (el) =>
                          el.child(
                            lcdClock(
                              clockDisplay,
                              st,
                              paneInfo.focused,
                              p,
                              t,
                              view.flashLabel,
                              view.flashFrame,
                              view.flashSeed,
                            ),
                          ),
                        ),
                    ),
            { h: expanded ? null : 25 },
          ),
        ).child(
          vfdCutout(
            paneInfo.focused,
            p,
            (bay) =>
              bay.id(`amp-ticker-${paneId}`).px(8)
                .when(expanded, (el) => el.py(5).items_start())
                .when(!expanded, (el) => el.items_center()).gap(6).cursor_pointer()
                .tooltip(expanded ? "Click to collapse status" : "Click to expand status")
                .hover((s) => s.bg(p.lcdSlotHover))
                .on_mouse_down("left", (_e, clickCx) => clickCx.stop_propagation())
                .on_click(toggleStatusBay).on_hover((isHov, hovCx) => {
                  view.isTickerHovered = isHov;
                  if (!isHov) {
                    view.tickerOffset = 0;
                    view.tickerPhase = 0;
                  }
                  hovCx.notify();
                }).when(!expanded, (el) =>
                  el.child(
                    etched(
                      div().min_w(0).flex_1().truncate().text_size(11).font_medium()
                        .text_color(view.isTickerHovered ? p.lcdPhosphor : lcdInk)
                        .child(displayTaskText),
                    ),
                  ),
                ).when(expanded, (el) => el.child(expandedTasks(ctx))).children(
                  links.map(({ url, label }) =>
                    Button.new("task-link-" + paneId + "-" + url).tab_stop(true).flex_none()
                      .flex().items_center().h(18).max_w(125).px(5).rounded(2).bg(p.lcdSlotBg)
                      .border_1().border_color(p.lcdSlotBorder).text_size(10.5).font_semibold()
                      .text_color(p.lcdPhosphor).cursor_pointer()
                      .accessibility_label("Open " + label).tooltip(url)
                      .hover((style) => style.text_color(p.lcdPeak).border_color(p.lcdPeak))
                      .focus((style) => style.border_1().border_color(p.lcdPeak))
                      .on_mouse_down("left", (_ev, linkCx) => linkCx.stop_propagation())
                      .on_click((_ev, linkCx) => {
                        linkCx.stop_propagation();
                        linkCx.open_url(url);
                      }).child(etched(div().truncate().child(label + " ↗"))),
                  ),
                ),
            { flex: true, h: expanded ? null : 25 },
          ),
        ).when(isShowUsage, (row) =>
          row.child(renderUsageBay(paneId, reading, paneInfo.focused, monoFont, p, t, { expanded })),
        ),
    );
}

function expandedTasks({ allPanes, paneInfo, paneId, captionText, etched, lcdInk, p, t }) {
  const tasks = paneInfo.terminal ? helperDestinations(allPanes, paneInfo.terminal) : [];
  tasks.sort((a, b) => Number(b.status === "blocked") - Number(a.status === "blocked"));
  return v_flex().flex_1().min_w(0).h_full().overflow_y_scrollbar().gap(2)
    .child(etched(div().w_full().flex_none().line_height("15px").text_size(11).font_medium().text_color(lcdInk)
      .when(tasks.length > 0, (el) => el.truncate().tooltip(captionText))
      .when(!tasks.length, (el) => el.whitespace_normal()).child(captionText)))
    .children(tasks.map(({ terminal, agent, status }) => {
      const title = agent.task || agent.alias || "Background task";
      const update = agent.update === title ? "" : agent.update;
      const state = agent.waits ? "WAIT" : { working: "RUN", blocked: "HELP", idle: "IDLE", done: "DONE" }[status] || "LIVE";
      const color = status === "blocked" ? t.blocked : agent.waits ? t.accent : p.lcdPhosphor;
      const hint = [state, title, update].filter(Boolean).join(" · ");
      return Button.new("amp-job-" + paneId + "-" + terminal).tab_stop(true).flex().flex_none().w_full()
        .h(16).items_center().gap(5).text_size(10.5).rounded(2).cursor_pointer().tooltip(hint).accessibility_label(hint)
        .hover((el) => el.bg(p.lcdSlotHover)).focus((el) => el.border_1().border_color(p.lcdPeak))
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
          cx.stop_propagation();
          run("terminal.peek", { terminal });
        })
        .child(etched(div().w(32).flex_none().text_color(color).child(state)))
        .child(etched(div().min_w(0).flex_1().truncate().text_color(lcdInk).child(title)))
        .when(Boolean(update), (el) => el.child(etched(div().min_w(0).flex_1().truncate()
          .text_color(status === "blocked" ? t.blocked : t.muted).child(update))));
    }));
}
