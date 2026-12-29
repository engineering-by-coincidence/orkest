import { appHome, exec, notify, openOverlay, window } from "herdr";

function remotePath(link) {
  const raw = link.raw;
  if (/^file:/i.test(raw)) {
    const uri = /^file:\/\/(?:localhost)?(\/[^?#]*)$/i.exec(raw);
    try { return uri && decodeURIComponent(uri[1]); } catch { return null; }
  }
  return link.line ? raw.replace(/(?::\d+(?::\d+|-\d+)?|#L\d+(?:-L?\d+)?)$/, "") : raw;
}

export function openFile(path) {
  return exec(window()?.platform === "macos" ? "/usr/bin/open" : "xdg-open", [path]);
}

export async function handleLink({ link, source }) {
  if (link.kind !== "file") return "pass";
  const path = source.machine ? remotePath(link) : link.path;
  if (!path || /[\x00-\x1f]/.test(path) || !/\.(png|jpe?g|webp|gif|html?|mp4)$/i.test(path)) return "pass";
  const video = /\.mp4$/i.test(path);
  if (!source.machine) {
    if (!video || !path.startsWith("/")) return "pass";
    const type = await exec("file", ["-Lb", "--mime-type", path]).catch(() => null);
    if (type?.stdout.trim() !== "video/mp4" || (await openFile(path).catch(() => null))?.code !== 0) {
      notify({ title: "Cannot open MP4", level: "warning", body: "Check the video file and your default player." });
    }
    return "handled";
  }
  const root = appHome();
  const args = [root + "/mods/ork-preview/fetch.sh", source.machine, source.cwd || "", path];
  try {
    const { code, stdout } = await exec("/bin/sh", args, { cwd: root, timeout: 22000 });
    if (code === 0) {
      const [file, w, h] = stdout.trim().split(" ");
      const compact = video || file.endsWith(".html");
      const media = video ? { video: { path, cwd: source.cwd || "", size: Number(w), checksum: h } }
        : { ratio: Number(w) / Number(h) || 0 };
      openOverlay({ mod: "ork-preview", kind: "dialog", width: compact ? 440 : 0.88, height: compact ? 146 : 0.86,
        props: { file, machine: source.machine, name: path.split("/").pop(), ...media } });
      return "handled";
    }
    const body = code === 65 && video ? "Choose an MP4 video up to 256 MiB."
      : code === 65 ? "Choose a PNG, JPEG, WebP, GIF or HTML file smaller than 8 MiB."
      : code === 127 ? "Add hc to your PATH or install it in ~/.local/bin."
      : "Check the file path and the connection to " + source.machine + ".";
    notify({ title: "Cannot preview file", level: "warning", body });
  } catch {
    notify({ title: "Preview unavailable", body: "Check the Herdr Core connection.", level: "warning" });
  }
  return "handled";
}
