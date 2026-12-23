// Pane context, shell header, effort badge, and action controls for `ork-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex } from "gpui-base";
import { div, image, svg } from "gpui-kit";
import { home, run, terminals } from "herdr";

import { channels, contrastInk, formatFolderPath } from "./shared/identity.js";
import { resumeButton, resumeTarget } from "./shared/resume.js";

export const PRIMARY = 14;

export function renderProgramIcon(program, size, color) {
  if (!program?.icon) return null;
  return program.tint
    ? svg(program.icon).size(size).flex_none().text_color(color)
    : image(program.icon).w(size).h(size).flex_none();
}

// Herdr exposes `shown` only for the focused pane. Other panes still report the
// displayed app alongside the underlying shell's terminal and program.
function restoredChild(source, host, list) {
  const session = host?.labels?.["ork.session"];
  if (!source?.program?.shell || !source.app || !session) return null;
  const matches = list.filter(
    (term) =>
      term.parent === source.terminal &&
      term.state === "live" &&
      term.labels?.["ork.session"] === session &&
      (!term.report?.app || term.report.app === source.app),
  );
  return matches.length === 1 ? matches[0] : null;
}

// A replacement belongs only to its host pane. A floating peek has no pane.
export function paneContext(source, focus, list) {
  const host = source?.terminal ? list.find((item) => item.address === source.terminal) : null;
  let liveTerm;
  if (source && focus?.pane === source.pane) {
    if (focus.shown && focus.shown !== source.terminal) {
      liveTerm = list.find((item) => item.address === focus.shown);
    }
  } else {
    liveTerm = restoredChild(source, host, list);
  }
  if (!liveTerm) return { paneInfo: source, liveTerm: host };
  // Resume assigns `ork.session` right away. Carry over only identity until the
  // harness hook sets the rest, never the previous task, status or quota.
  if (
    host?.labels?.["ork.session"] &&
    liveTerm.parent === source.terminal &&
    liveTerm.labels?.["ork.session"] === host.labels["ork.session"]
  ) {
    liveTerm = {
      ...liveTerm,
      labels: {
        "ork.session": host.labels["ork.session"],
        "ork.name": host.labels["ork.name"],
        "ork.harness": host.labels["ork.harness"],
        "ork.model": host.labels["ork.model"],
        "ork.effort": host.labels["ork.effort"],
        ...liveTerm.labels,
      },
    };
  }
  return {
    liveTerm,
    paneInfo: {
      ...source,
      terminal: liveTerm.address,
      name: null,
      title: liveTerm.title,
      cwd: liveTerm.cwd,
      program: liveTerm.program,
      status: liveTerm.status,
    },
  };
}

export function isAgentPane(paneInfo, labels = {}) {
  const program = paneInfo?.program;
  if (program?.shell) return false;
  const name = labels["ork.name"];
  return Boolean(
    program?.agent ||
    paneInfo?.status ||
    (typeof name === "string" && name.trim()) ||
    labels["ork.session"] ||
    labels["ork.run"],
  );
}

export function resolvePaneStatus(paneStatus, labelState) {
  if (paneStatus === "error" || paneStatus === "blocked" || labelState === "asking") {
    return "blocked";
  }
  if (paneStatus === "done" || paneStatus === "working") return paneStatus;
  if (labelState === "working") return "working";
  if (paneStatus) return paneStatus;
  if (labelState === "idle" || labelState === "interrupted") return "idle";
  return "";
}

function renderActionButton(t, id, iconName, label, command, args) {
  return div()
    .id(id)
    .p(3)
    .rounded(4)
    .text_color(t.dim)
    .tooltip(label)
    .hover((s) => s.bg(t.hover).text_color(t.foreground))
    .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
    .on_click((_e, cx) => {
      cx.stop_propagation();
      run(command, args);
    })
    .child(svg(`mods/pane/${iconName}.svg`).size(13));
}

export function renderUsageButton(paneId, reading, t) {
  const label = reading?.label || "Usage";
  return Button.new("ph-usage-" + paneId)
    .tab_stop(true)
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .h(22)
    .px(6)
    .rounded(5)
    .bg(t.background)
    .cursor_pointer()
    .text_size(PRIMARY)
    .font_medium()
    .text_color(reading?.warning ? t.blocked : t.foreground)
    .accessibility_label("Open Usage" + (reading ? " · " + label + " · " + reading.hint : ""))
    .tooltip([reading?.hint, "Open Usage"].filter(Boolean).join("\n"))
    .hover((style) => style.bg(t.hover).text_color(t.foreground))
    .focus((style) => style.border_2().border_color(t.accent))
    .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
    .on_click((_e, cx) => {
      cx.stop_propagation();
      run("layout.select", { stack: "panel-body", child: "ork" });
      run("layout.show", { id: "panel" });
      run("ork.usage");
    })
    .child(div().max_w(252).truncate().child(label));
}

export function renderEffortBadge(level, label, background, t) {
  if (!level) return div().text_size(PRIMARY).text_color(t.muted).child(label);
  const isMax = label === "max";
  const palette =
    contrastInk(channels(background)) === 0
      ? ["#00634d", "#154fa3", "#804200", "#a32648"]
      : ["#6ae1bd", "#80beff", "#ffc366", "#ff8f9c"];
  const ink = isMax ? "#211834" : palette[level - 1];
  const bars = h_flex()
    .items_end()
    .gap(1.5)
    .h(11)
    .children(
      [4, 6, 8, 10].map((height, index) =>
        div()
          .w(2)
          .h(height)
          .rounded(1)
          .bg(index < level ? ink : `${ink}38`),
      ),
    );
  return h_flex()
    .relative()
    .flex_none()
    .items_center()
    .justify_center()
    .h(20)
    .gap(5)
    .rounded(5)
    .tooltip(`Effort: ${label}`)
    .when(isMax, (el) =>
      el
        .w(58)
        .child(image("mods/ork-pane/max-sheen.svg").absolute().top(0).left(0).w(58).h(20)),
    )
    .when(!isMax, (el) => el.px(6).border_1().border_color(`${ink}55`).bg(`${ink}18`))
    .child(bars)
    .child(div().text_size(PRIMARY).font_semibold().text_color(ink).child(label));
}

export function appendZoomPill(container, paneId, paneInfo, allPanes, t) {
  return container.child(
    h_flex()
      .id(`ph-zoomed-${paneId}`)
      .flex_none()
      .h(19)
      .px(6)
      .gap(4)
      .items_center()
      .rounded(5)
      .bg(`${t.accent}20`)
      .text_size(PRIMARY)
      .font_medium()
      .text_color(t.accent)
      .cursor_pointer()
      .hover((s) => s.bg(`${t.accent}32`))
      .tooltip("Show all panes")
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click((_e, cx) => {
        cx.stop_propagation();
        run("pane.zoom", { pane: paneId });
      })
      .child(svg("mods/pane/unzoom.svg").size(11))
      .child(`Zoomed · ${allPanes.filter((o) => o.tab === paneInfo.tab).length}`),
  );
}

export function appendHoverControls(container, paneId, paneInfo, t) {
  return container.child(
    h_flex()
      .flex_none()
      .items_center()
      .gap(2)
      .child(
        renderActionButton(t, `ph-r-${paneId}`, "split-right", "Split right", "pane.split", {
          direction: "right",
          pane: paneId,
        }),
      )
      .child(
        renderActionButton(t, `ph-d-${paneId}`, "split-down", "Split down", "pane.split", {
          direction: "down",
          pane: paneId,
        }),
      )
      .child(
        renderActionButton(
          t,
          `ph-z-${paneId}`,
          paneInfo.zoomed ? "unzoom" : "zoom",
          paneInfo.zoomed ? "Unzoom pane" : "Zoom pane",
          "pane.zoom",
          { pane: paneId },
        ),
      )
      .child(
        renderActionButton(t, `ph-x-${paneId}`, "close", "Close pane", "pane.close", {
          pane: paneId,
        }),
      ),
  );
}

export function renderPlainShellHeader(view, paneId, paneInfo, allPanes, t, background) {
  const resume = resumeTarget(paneInfo, terminals());
  const fallbackTitle =
    paneInfo.title && paneInfo.title !== paneInfo.terminal && !/^t\d+$/u.test(paneInfo.title)
      ? paneInfo.title
      : null;
  const displayName =
    paneInfo.name ||
    ((paneInfo.program?.agent || paneInfo.program?.shell) && paneInfo.program.name) ||
    fallbackTitle ||
    paneInfo.program?.name ||
    "terminal";
  const pic = renderProgramIcon(paneInfo.program, 13, paneInfo.focused ? t.foreground : t.dim);
  const folder = formatFolderPath(paneInfo.cwd, home());
  const locationText = paneInfo.branch ? `${folder} · ${paneInfo.branch}` : folder;

  return h_flex()
    .id(`pane-head-${paneId}`)
    .size_full()
    .px(14)
    .gap(8)
    .items_center()
    .when(!background, (el) => el.bg(t.background))
    .text_size(PRIMARY)
    .on_hover((isHovered, cx) => {
      view.isHovered = isHovered;
      cx.notify();
    })
    .on_click(() => run("pane.focus", { pane: paneId }))
    .when(Boolean(pic), (el) =>
      el.child(
        div()
          .flex_none()
          .opacity(paneInfo.focused || background ? 1 : 0.6)
          .child(pic),
      ),
    )
    .child(
      div()
        .flex_none()
        .truncate()
        .max_w(220)
        .font_medium()
        .text_color(paneInfo.focused ? t.foreground : t.muted)
        .child(displayName),
    )
    .when(paneInfo.zoomed, (el) => appendZoomPill(el, paneId, paneInfo, allPanes, t))
    .child(div().flex_1().min_w(0).truncate().text_color(t.dim).child(locationText))
    .when(Boolean(resume), (el) => el.child(resumeButton(resume, t)))
    .when(view.isHovered, (el) => appendHoverControls(el, paneId, paneInfo, t));
}
