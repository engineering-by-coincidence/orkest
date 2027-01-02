import { h_flex } from "gpui-base";
import { div, View } from "gpui-kit";
import { layout, props, run, settings, shared, spaces, theme } from "herdr";
import { PaneActions } from "./pane-actions.js";
import { ampMonoFont } from "./shared/amp-palette.js";
import { contextLine, navigationPanes, tabContext } from "./shared/navigation.js";
import { locatePane, measurePane } from "./shared/pane-details.js";
import { findNode } from "./shared/sidebar.js";

export default class PaneTitle extends View {
  init(_props, cx) {
    this.hover = false;
    const amp = findNode(layout(), "pane-details")?.content?.mod === "ork-amp-pane";
    this.actions = new PaneActions(cx, amp ? () => run("ork-amp-pane.shade") : null);
  }

  close() {
    this.actions.close();
  }

  render() {
    const pane = props()?.pane;
    const panes = navigationPanes();
    const info = panes.find((p) => p.pane === pane);
    if (!info) return div();
    const t = theme();
    const { agent, name, title, program } = info;
    const split = panes.some((p) => p.tab === info.tab && p.pane !== pane);
    const space = spaces().find((s) => s.active);
    const tab = !split && space?.tabs.find((item) => item.id === info.tab);
    const tabName = tab && tabContext(space, tab, [info]).name;
    const desk = ["ork", "ork-amp"].includes(info.mod);
    const task = agent?.task;
    const alias = name || agent?.alias;
    const identity = (alias !== tabName && alias) || (desk && "Orkest") || (!agent && title) || program?.name || "Terminal";
    const caption = task && task !== tabName ? task : (agent && !split && (info.branch || agent.model));
    const hint = contextLine(task, identity, agent?.full, program?.name, info.cwd);
    const shaded = findNode(layout(), "pane-details")?.size?.px <= 36;
    return h_flex().id("pane-title-" + pane).size_full().relative().overflow_hidden().items_center().gap(8).pl(10).pr(4)
      .font_family(ampMonoFont(settings(), shared)).text_size(11.5).accessibility_label(hint)
      .bg(info.focused ? t.chrome : t.background).text_color(info.focused ? t.foreground : t.muted)
      .border_b_1().border_color(t.border)
      .on_size_change(({ width }) => measurePane(pane, width))
      .on_window_mouse_move(({ bounds, pressed_button }) => {
        if (!split || info.zoomed || pressed_button || !Number.isFinite(bounds?.x) || this.left === bounds.x) return;
        this.left = bounds.x;
        locatePane(pane, bounds.x);
      })
      .on_hover((over, cx) => { this.hover = over; cx.notify(); })
      .on_click(() => run("pane.focus", { pane }))
      .child(h_flex().flex_1().min_w(0).items_center().gap(8).tooltip(hint)
        .child(div().truncate().min_w(0).text_size(11).font_medium()
          .when(Boolean(caption), (el) => el.flex_none().max_w(110))
          .text_color(split && info.focused ? t.accent : t.muted).child(identity))
        .when(Boolean(caption && caption !== identity), (row) => row
          .child(div().w(1).h(11).flex_none().bg(t.border))
          .child(div().min_w(0).truncate().child(caption))))
      .child(this.actions.render(this.hover, info, t, shaded));
  }
}
