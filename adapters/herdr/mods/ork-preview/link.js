import { appHome, exec, notify, openOverlay } from "herdr";

function remotePath(link) {
  const raw = link.raw;
  if (/^file:/i.test(raw)) {
    const uri = /^file:\/\/(?:localhost)?(\/[^?#]*)$/i.exec(raw);
    try { return uri && decodeURIComponent(uri[1]); } catch { return null; }
  }
  return link.line ? raw.replace(/(?::\d+(?::\d+|-\d+)?|#L\d+(?:-L?\d+)?)$/, "") : raw;
}

export async function handleLink({ link, source }) {
  if (!source.machine || link.kind !== "file") return "pass";
  const path = remotePath(link);
  if (!path || /[\x00-\x1f]/.test(path) || !/\.(png|jpe?g|webp|gif|html?)$/i.test(path)) return "pass";
  const root = appHome();
  const args = [root + "/mods/ork-preview/fetch.sh", source.machine, source.cwd || "", path];
  try {
    const { code, stdout } = await exec("/bin/sh", args, { cwd: root, timeout: 22000 });
    if (code === 0) {
      const [file, w, h] = stdout.trim().split(" ");
      const html = file.endsWith(".html");
      openOverlay({ mod: "ork-preview", kind: "dialog", width: html ? 440 : 0.88, height: html ? 146 : 0.86,
        props: { file, ratio: Number(w) / Number(h) || 0, machine: source.machine, name: path.split("/").pop() } });
      return "handled";
    }
    const body = code === 65 ? "Choose a PNG, JPEG, WebP, GIF or HTML file smaller than 8 MiB."
      : code === 127 ? "Add hc to your PATH or install it in ~/.local/bin."
      : "Check the file path and the connection to " + source.machine + ".";
    notify({ title: "Cannot preview file", level: "warning", body });
  } catch {
    notify({ title: "Preview unavailable", body: "Check the Herdr Core connection.", level: "warning" });
  }
  return "handled";
}
