// Each suite gets its own installation, so module state and the configured executable are local to it.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

function scripts(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const file = join(dir, entry.name);
    if (entry.isDirectory()) return scripts(file);
    return entry.isFile() && entry.name.endsWith(".js") ? [file] : [];
  });
}

export function withInstalledMods(setup) {
  let root;
  before(async () => {
    root = mkdtempSync(join(tmpdir(), "ork-herdr-"));
    const herdrHome = join(root, "herdr-home");
    const fakeOrk = join(root, "ork");
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
    const installer = fileURLToPath(new URL("../../install.sh", import.meta.url));
    execFileSync("sh", [installer, "--ork", fakeOrk], { env: { ...process.env, HERDR_APP_HOME: herdrHome } });
    const mods = join(herdrHome, "mods");
    const load = (file) => import(pathToFileURL(file).href);
    const loadMod = async (name) => (await load(join(mods, name, "main.js"))).default;
    const loadAll = async () => {
      const files = scripts(mods).sort();
      for (const file of files) await load(file);
      return files.length;
    };
    await setup({ herdrHome, fakeOrk, loadMod, loadAll, loadFile: (rel) => load(join(mods, rel)) });
  });
  after(() => { if (root) rmSync(root, { recursive: true, force: true }); });
}
