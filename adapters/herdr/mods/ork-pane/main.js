// Low-key graphical GPUI Agent Bar (`ork-pane`) for Herdr Desktop (`layouts/ork.json`).
// Two rows keep the current task visible as pane width changes.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, v_flex } from "gpui-base";
import { div, svg, View } from "gpui-kit";
import { focused, panes, props, run, settings, shared, terminals, theme } from "herdr";

import {
  appendZoomPill,
  isAgentPane,
  paneContext,
  PRIMARY,
  renderEffortBadge,
  renderPlainShellHeader,
  renderProgramIcon,
  renderUsageButton,
  resolvePaneStatus,
} from "./pane-header.js";
import {
  botIconForStatus,
  martianColorKey,
  parseAgentIdentity,
  programInk,
  repoBasename,
  shortMartianName,
  shownEffort,
  taskCaption,
  taskLinks,
} from "./shared/identity.js";
import { renderDetails } from "./shared/pane-details.js";
import { paneUsage, terminalUsage } from "./shared/quota-live.js";
import { readPaneQuota, stopPaneQuota } from "./shared/remote-quota.js";
import { checkShell, stopShellCheck } from "./shared/resume.js";
import { isWaiting } from "./shared/worker.js";

export { isAgentPane, paneContext, paneUsage, taskCaption, taskLinks, terminalUsage };

export default class OrkPane extends View {
  init(initial, cx) {
    if (!initial?.forPane && (initial?.role || props()?.role) === "details") {
      this.details = new Map();
      return;
    }
    this.paneId = initial?.forPane;
    this.isCopied = false;
    this.barWidth = 720;
    this.copyTimer = null;
  }

  close() {
    if (this.details) {
      this.isDisposed = true;
      for (const child of this.details.values()) child.close();
      this.details.clear();
      return;
    }
    stopShellCheck(this);
    stopPaneQuota(this);
    this.copyTimer?.cancel?.();
    this.copyTimer = null;
  }

  render(cx) {
    if (this.details) return renderDetails(this.details, OrkPane, cx);
    const paneId = this.paneId || props()?.pane;
    const allPanes = panes();
    const source = allPanes.find((item) => item.pane === paneId);
    const list = terminals();
    const { paneInfo: shown, liveTerm } = paneContext(source, focused(), list, allPanes);
    const paneInfo = checkShell(this, cx, shown, list);
    if (!paneInfo) { stopPaneQuota(this); return div(); }

    const base = theme();
    const background = paneInfo.program_background;
    const t = base;
    const labels = liveTerm?.labels && typeof liveTerm.labels === "object" ? liveTerm.labels : {};

    if (!isAgentPane(paneInfo, labels)) {
      stopPaneQuota(this);
      return renderPlainShellHeader(
        this,
        paneId,
        paneInfo,
        allPanes,
        background ? programInk(base, background) : base,
        background,
      );
    }

    const field = (key) =>
      typeof labels["ork." + key] === "string" ? labels["ork." + key].trim() : "";
    const rawAgentName = field("name");
    const runNum = field("run");
    const telemetry = shared("ork.telemetry") || {};
    const sessionKey = field("session");
    const sharedAgent =
      sessionKey && !paneInfo.terminal?.includes("/")
        ? telemetry?.agentsBySession?.[sessionKey]
        : null;

    const fullAgentName =
      rawAgentName ||
      sharedAgent?.fullName ||
      (runNum ? `run ${runNum}` : "") ||
      paneInfo.program?.name ||
      "agent";
    const displayName =
      paneInfo.name || shortMartianName(fullAgentName, paneInfo.program?.name || "agent");
    const rawModel = field("model") || sharedAgent?.modelShort || "";
    const rawEffort = shownEffort(field("effort"), sharedAgent) || sharedAgent?.effortLabel || "";
    const identity = parseAgentIdentity(fullAgentName, rawModel, rawEffort);
    const sigColor = t[martianColorKey(fullAgentName)] || t.accent;

    const st = resolvePaneStatus(paneInfo.status, field("state"));
    const rawFocus = field("focus") || sharedAgent?.task || "";
    const repo = repoBasename(paneInfo.cwd);
    const cleanPaneTitle =
      paneInfo.title &&
      paneInfo.title !== paneInfo.terminal &&
      !/^t\d+$/u.test(paneInfo.title) &&
      !/^[^/\s]+@[^:\s]+:/u.test(paneInfo.title)
        ? paneInfo.title.replace(/\s*\|\s*[0-9a-f]{6,}[0-9a-f-….]*$/iu, "").trim()
        : "";
    const task = rawFocus || cleanPaneTitle || repo;
    const width = this.barWidth / (Number(settings().zoom) || 1);
    const available =
      width - (paneInfo.zoomed && width >= 350 ? 96 : 0);
    const model = identity.modelShort;
    const effort = identity.effortLabel || rawEffort;
    const waits = st === "working" && isWaiting(labels);
    const state = waits ? "Waiting" :
      { working: "Working", blocked: "Needs you", done: "Done", idle: "Idle" }[st] || (paneInfo.resumed ? "Live" : "Unknown");
    const stateColor = st === "blocked" ? t.blocked : waits ? t.accent : t.muted;
    const tint = paneInfo.focused ? sigColor : t.muted;
    const botTint = st === "blocked" ? t.blocked : tint;
    const details = [
      fullAgentName,
      state,
      [model, effort].filter(Boolean).join(" · "),
      repo,
      task,
    ]
      .filter(Boolean)
      .join("\n");
    const harness = field("harness") || paneInfo.program?.key || sharedAgent?.harness || "";
    const reading = readPaneQuota(this, cx,
      telemetry,
      paneInfo.terminal,
      liveTerm,
      harness,
      rawModel || model,
    );
    const isShowUsage = width >= 400;
    const taskWidth = width - (isShowUsage && reading?.label?.length > 20 ? 100 : 0);
    const links = taskLinks(rawFocus).slice(0, taskWidth >= 700 ? 2 : Number(taskWidth >= 360));
    const progIcon = renderProgramIcon(paneInfo.program, 14, t.dim);
    const headerBackground = paneInfo.focused ? t.raised : t.canvas;

    return v_flex()
      .id(`pane-head-${paneId}`)
      .size_full()
      .px(width < 420 ? 9 : 14)
      .justify_center()
      .gap(2)
      .border_l_4()
      .border_color(paneInfo.focused ? t.accent : t.border)
      .bg(headerBackground)
      .on_size_change(({ width: nextWidth }, cx) => {
        if (Math.abs(nextWidth - this.barWidth) < 4) return;
        this.barWidth = nextWidth;
        cx.notify();
      })
      .on_click(() => run("pane.focus", { pane: paneId }))
      .child(
        h_flex()
          .w_full()
          .items_center()
          .gap(8)
          .child(
            h_flex()
              .id(`ph-bot-${paneId}`)
              .flex_none()
              .h(25)
              .px(3)
              .gap(5)
              .items_center()
              .rounded(5)
              .cursor_pointer()
              .tooltip(`${rawAgentName || displayName} · click to copy`)
              .hover((s) => s.bg(t.hover))
              .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
              .on_click((_e, cx) => {
                cx.stop_propagation();
                cx.write_to_clipboard(rawAgentName || displayName);
                this.isCopied = true;
                this.copyTimer?.cancel?.();
                this.copyTimer = cx.timer.after(1200, (timerCx) => {
                  this.isCopied = false;
                  timerCx.notify();
                });
                cx.notify();
              })
              .child(svg(botIconForStatus(st)).size(16).flex_none().text_color(botTint))
              .child(
                div()
                  .font_semibold()
                  .text_size(PRIMARY)
                  .text_color(paneInfo.focused ? t.foreground : t.muted)
                  .max_w(Math.min(168, Math.max(48, available * 0.29)))
                  .truncate()
                  .child(this.isCopied ? "Copied" : displayName),
              ),
          )
          .when(available >= 300 && Boolean(model || progIcon || effort), (el) =>
            el.child(
              h_flex()
                .min_w(0)
                .items_center()
                .gap(6)
                .tooltip([model, effort].filter(Boolean).join(" · "))
                .when(Boolean(progIcon), (inner) => inner.child(progIcon))
                .when(Boolean(model), (inner) =>
                  inner.child(
                    div()
                      .min_w(0)
                      .truncate()
                      .max_w(available * 0.34)
                      .font_medium()
                      .text_size(PRIMARY)
                      .text_color(t.dim)
                      .child(model),
                  ),
                )
                .when(available >= 300 && Boolean(effort), (inner) =>
                  inner.child(
                    renderEffortBadge(identity.effortLevel, effort, headerBackground, t, available < 390),
                  ),
                ),
            ),
          )
          .child(div().flex_1())
          .when(available >= 530 && Boolean(repo) && task !== repo, (el) =>
            el.child(
              h_flex()
                .min_w(0)
                .items_center()
                .gap(4)
                .text_color(t.dim)
                .tooltip(paneInfo.cwd)
                .child(svg("mods/workspace-chrome/folder.svg").size(13).flex_none())
                .child(
                  div().min_w(0).max_w(available * 0.19).truncate().text_size(PRIMARY).child(repo),
                ),
            ),
          )
          .when(paneInfo.zoomed && width >= 350, (el) =>
            appendZoomPill(el, paneId, paneInfo, allPanes, t),
          )
          .when(available >= 135, (el) =>
            el.child(
              h_flex()
                .flex_none()
                .gap(6)
                .items_center()
                .text_size(PRIMARY)
                .when(st === "blocked", (inner) => inner.font_semibold())
                .text_color(stateColor)
                .accessibility_label(state)
                .when(st === "blocked", (inner) =>
                  inner.child(svg("mods/ork/bot-alert.svg").size(14).text_color(stateColor)),
                )
                .when(st !== "blocked", (inner) =>
                  inner.child(div().size(6).rounded_full().bg(stateColor)),
                )
                .tooltip(state)
                .when(available >= 205, (line) => line.child(state)),
            ),
          ),
      )
      .child(
        h_flex()
          .w_full()
          .items_center()
          .gap(8)
          .tooltip(details)
          .child(
            div()
              .min_w(0)
              .flex_1()
              .truncate()
              .text_size(PRIMARY)
              .font_medium()
              .text_color(t.foreground)
              .child(taskCaption(task, links)),
          )
          .children(
            links.map(({ url, label }) =>
              Button.new("task-link-" + paneId + "-" + url)
                .tab_stop(true)
                .flex_none()
                .flex()
                .items_center()
                .h(22)
                .max_w(125)
                .px(6)
                .rounded(5)
                .bg(t.background)
                .text_size(PRIMARY)
                .font_semibold()
                .text_color(t.working)
                .cursor_pointer()
                .accessibility_label("Open " + label)
                .tooltip(url)
                .hover((style) => style.text_color(t.accent))
                .focus((style) => style.border_2().border_color(t.accent))
                .on_mouse_down("left", (_ev, cx) => cx.stop_propagation())
                .on_click((_ev, cx) => {
                  cx.stop_propagation();
                  cx.open_url(url);
                })
                .child(div().truncate().child(label + " ↗")),
            ),
          )
          .when(isShowUsage, (line) => line.child(renderUsageButton(paneId, reading, t))),
      );
  }
}
