// Plain shell pane header (with Resume button for exited sessions) for `ork-amp-pane`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex } from "gpui-base";
import { Background, div, image, svg } from "gpui-kit";
import { home, run, settings, shared, terminals } from "herdr";

import { appendZoomPill } from "./pane-widgets.js";
import { ampMonoFont } from "./shared/amp-palette.js";
import { AMP_FULL_RECT, ampPaintPath } from "./shared/amp-ui.js";
import { formatFolderPath } from "./shared/identity.js";
import { resumeButton, resumeTarget } from "./shared/resume.js";
import { SECONDARY } from "./vfd.js";

export function renderProgramIcon(program, size, color) {
  if (!program?.icon) return null;
  return program.tint
    ? svg(program.icon).size(size).flex_none().text_color(color)
    : image(program.icon).w(size).h(size).flex_none();
}

export function renderPlainShellHeader(view, paneId, paneInfo, allPanes, t, p, background) {
  const resume = resumeTarget(paneInfo, terminals());
  const fallbackTitle =
    paneInfo.title && paneInfo.title !== paneInfo.terminal && !/^t\d+$/u.test(paneInfo.title)
      ? paneInfo.title
      : null;
  const displayName =
    paneInfo.name ||
    (["ork", "ork-amp"].includes(paneInfo.mod) && "Orkest") ||
    ((paneInfo.program?.agent || paneInfo.program?.shell) && paneInfo.program.name) ||
    fallbackTitle ||
    paneInfo.program?.name ||
    "terminal";
  const pic = renderProgramIcon(paneInfo.program, 13, paneInfo.focused ? t.foreground : t.dim);
  const folder = formatFolderPath(paneInfo.cwd, home());
  const locationText = paneInfo.branch ? `${folder} · ${paneInfo.branch}` : folder;
  const monoFont = ampMonoFont(settings(), shared);

  return h_flex().id(`pane-head-${paneId}`).relative().size_full().px(12).gap(8).items_center()
    .font_family(monoFont).border_t_1()
    .border_color(paneInfo.focused ? p.sheenFocus : p.sheenIdle).when(!background, (el) =>
      el.child(
        ampPaintPath(
          AMP_FULL_RECT,
          Background.linear_gradient(
            180,
            paneInfo.focused ? p.faceFocusTop : p.faceIdleTop,
            paneInfo.focused ? p.faceFocusBot : p.faceIdleBot,
          ),
        ).absolute().top(0).left(0).size_full(),
      ),
    ).text_size(SECONDARY).on_size_change(({ width }, cx) => {
      if (Math.abs(view.barWidth - width) < 4) return;
      view.barWidth = width;
      cx.notify();
    }).on_click(() => run("pane.focus", { pane: paneId })).when(Boolean(pic), (el) =>
      el.child(
        div().flex_none().opacity(paneInfo.focused || background ? 1 : 0.6).child(pic),
      ),
    ).child(
      div().min_w(0).flex_initial().truncate().max_w(220).font_medium()
        .text_color(paneInfo.focused ? t.foreground : t.muted).child(displayName),
    ).when(paneInfo.zoomed && view.barWidth >= 380, (el) => appendZoomPill(el, paneId, paneInfo, allPanes, t))
    .child(div().flex_1().min_w(0).truncate().text_color(t.dim).child(locationText))
    .when(Boolean(resume), (el) => el.child(resumeButton(resume, t)));
}
