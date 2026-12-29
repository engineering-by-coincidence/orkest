import { View, div, image } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { appHome, checking, closeOverlay, exec, props, theme } from "herdr";
import { openFile } from "./link.js";

export default class Preview extends View {
  init(_, cx) {
    const { file, video, machine } = props() || {};
    if (!/^\.ork-preview\.[A-Za-z0-9]{10}\/(image\.(png|jpg|webp|gif)|report\.html|video\.mp4)$/.test(file)) return;
    this.file = file;
    if (checking() || !(video || file.endsWith(".html"))) return;
    this.status = video ? "Receiving video…" : "Opening a static preview…";
    this.detail = video ? "Close to cancel the transfer." : "Scripts and linked assets are off. Close to discard the local copy.";
    cx.spawn(async (ctx) => {
      const target = video ? "video player" : "browser";
      try {
        if (video) await this.receive(video, machine, ctx);
        if (this.closed) return;
        const result = await openFile(appHome() + "/" + file);
        this.status = result.code === 0 ? (video ? "Video sent to your player." : "Static preview opened in your browser.")
          : "Could not open your " + target + ".";
      } catch {
        this.status = "Could not open preview.";
        this.detail = "Check the file, connection and " + target + ".";
      }
      ctx.notify();
    });
  }

  async receive({ path, cwd, size, checksum }, machine, cx) {
    let offset = 0;
    while (offset < size && !this.closed) {
      const args = [appHome() + "/mods/ork-preview/fetch.sh", machine, cwd, path, this.file, String(offset), String(size), checksum];
      const part = await exec("/bin/sh", args, { cwd: appHome(), timeout: 22000 });
      if (this.closed) return;
      if (part.code !== 0 || !(Number(part.stdout) > offset)) throw new Error("Incomplete video");
      offset = Number(part.stdout);
      this.status = "Receiving video · " + Math.floor(100 * offset / size) + "%";
      cx.notify();
    }
    this.status = "Opening video…";
    this.detail = "Close after playback to discard the local copy.";
    cx.notify();
  }

  content(ratio) {
    if (this.status) return v_flex().gap(6).child(this.status)
      .child(div().text_color(theme().muted).child(this.detail));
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
    this.closed = true;
    if (this.file) {
      const cleanup = 'test ! -L "$1" && rm -f "$2" && rmdir "$1"';
      await exec("/bin/sh", ["-c", cleanup, "preview", this.file.split("/")[0], this.file], { cwd: appHome() });
    }
  }
}
