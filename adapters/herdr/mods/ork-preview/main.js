import { View, div, image } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { appHome, checking, closeOverlay, exec, props, theme, window } from "herdr";

export default class Preview extends View {
  init(_, cx) {
    const { file } = props() || {};
    if (!/^\.ork-preview\.[A-Za-z0-9]{10}\/(image\.(png|jpg|webp|gif)|report\.html)$/.test(file)) return;
    this.file = file;
    if (file.endsWith(".html") && !checking()) {
      this.status = "Opening a static preview…";
      const opener = window()?.platform === "macos" ? "/usr/bin/open" : "xdg-open";
      cx.spawn(async (ctx) => {
        const result = await exec(opener, [appHome() + "/" + file]).catch(() => null);
        this.status = result?.code === 0 ? "Static preview opened in your browser." : "Could not open your browser.";
        ctx.notify();
      });
    }
  }

  content(ratio) {
    if (this.status) return v_flex().gap(6).child(this.status)
      .child(div().text_color(theme().muted).child("Scripts and linked assets are off. Close to discard the local copy."));
    if (!this.file) return div();
    const { width, height } = this.bounds || {};
    const w = Math.min(width, height * ratio);
    return v_flex().id("screen").flex_1().min_h_0().w_full().items_center().justify_center().overflow_hidden()
      .on_size_change((size, cx) => { this.bounds = size; cx.notify(); })
      .child(w > 0 ? image(this.file).w(w).h(w / ratio) : image(this.file).size_full());
  }

  render() {
    const t = theme(), { name, machine, overlay, ratio } = props() || {};
    return v_flex().size_full().bg(t.surface).text_color(t.foreground).text_size(14).p(12).gap(10)
      .child(h_flex().items_center().gap(12)
        .child(div().text_color(t.accent).child(machine || ""))
        .child(div().flex_1().truncate().child(name || "Preview"))
        .child(div().id("close").cursor_pointer().px(8).py(4).rounded(5).bg(t.raised)
          .hover((s) => s.bg(t.hover)).on_click(() => closeOverlay(overlay)).child("Close  ·  Esc")))
      .child(this.content(ratio));
  }

  async close() {
    if (this.file) {
      const cleanup = 'test ! -L "$1" && rm -f "$2" && rmdir "$1"';
      await exec("/bin/sh", ["-c", cleanup, "preview", this.file.split("/")[0], this.file], { cwd: appHome() });
    }
  }
}
