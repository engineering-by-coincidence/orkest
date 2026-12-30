// Keep the hit targets and tab order stable as the pointer crosses the header.
import { Button, h_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { run } from "herdr";

const STEP = 21;

export class PaneActions {
  constructor(cx, toggleShade) {
    this.toggleShade = toggleShade;
    this.handles = Array.from({ length: toggleShade ? 5 : 4 }, () => cx.focus_handle());
    this.width = STEP * this.handles.length;
  }

  close() {
    for (const h of this.handles) h.release();
  }

  render(hovered, { pane, zoomed }, t, shaded = false) {
    const shown = hovered || this.handles.some((h) => h.is_focused());
    const row = h_flex().id("ph-actions-" + pane).w(this.width).flex_none().items_center().gap(1)
      .when(!shown, (el) => el.absolute().right(4).top(0).bottom(0));
    let index = 0;
    const action = (key, icon, label, activate) => {
      const handle = this.handles[index++];
      row.child(Button.new("ph-" + key + "-" + pane).track_focus(handle).tab_stop(true)
        .flex().flex_none().w(STEP - 1).h(19).rounded(3).items_center().justify_center().cursor_pointer()
        .border_1().border_color("#00000000")
        .tooltip(label).accessibility_label(label).text_color(t.muted).opacity(shown ? 1 : 0)
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .focus((s) => s.opacity(1).bg(t.selected).border_color(t.accent).text_color(t.foreground))
        .on_mouse_down("left", (_event, cx) => cx.stop_propagation())
        .on_click((_event, cx) => {
          cx.stop_propagation();
          if (shown || handle.is_focused()) activate(cx);
        }).child(icon));
    };
    const glyph = (key) => svg("mods/pane/" + key + ".svg").size(13);
    action("r", glyph("split-right"), "Split right", () => run("pane.split", { pane, direction: "right" }));
    action("d", glyph("split-down"), "Split down", () => run("pane.split", { pane, direction: "down" }));
    action("z", glyph(zoomed ? "unzoom" : "zoom"), zoomed ? "Unzoom pane" : "Zoom pane", () => run("pane.zoom", { pane }));
    if (this.toggleShade) {
      action("shade", div().text_size(14).child(shaded ? "=" : "−"),
        shaded ? "Expand full deck" : "WindowShade (compact bar)", this.toggleShade);
    }
    action("x", glyph("close"), "Close pane", () => run("pane.close", { pane }));
    return row;
  }
}
