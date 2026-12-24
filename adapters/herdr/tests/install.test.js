// Integration tests for `adapters/herdr/install.sh` in temporary Herdr homes:
// new install, re-install/update, user-modified files, foreign files, symlinks, `--check`, `--remove`.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

function makeSandbox() {
  const root = mkdtempSync(path.join(tmpdir(), "ork-herdr-install-test-"));
  const herdrHome = path.join(root, "herdr-app");
  const binDir = path.join(root, "bin");
  mkdirSync(binDir, { recursive: true });
  const orkPath = path.join(binDir, "ork");
  writeFileSync(orkPath, "#!/bin/sh\nexit 0\n");
  chmodSync(orkPath, 0o755);
  return { root, herdrHome, binDir, orkPath };
}

function runInstall(herdrHome, args = [], extraEnv = {}) {
  return spawnSync("sh", [INSTALL_SH, ...args], {
    encoding: "utf8",
    env: {
      ...process.env,
      HERDR_APP_HOME: herdrHome,
      ...extraEnv,
    },
  });
}

describe("adapters/herdr/install.sh", () => {
  it("supports --check without creating or modifying anything", () => {
    const sb = makeSandbox();
    try {
      const res = runInstall(sb.herdrHome, ["--check", "--ork", sb.orkPath]);
      assert.equal(res.status, 0, res.stderr);
      assert.match(res.stdout, /would install: mods\/ork\/main\.js/u);
      assert.match(res.stdout, /would install: layouts\/ork\.json/u);
      assert.match(res.stdout, /would install: layouts\/ork\.svg/u);
      assert.equal(existsSync(sb.herdrHome), false);
    } finally {
      rmSync(sb.root, { recursive: true, force: true });
    }
  });

  it("installs new files, embeds absolute ork path, copies shared files, and is idempotent on repeat", () => {
    const sb = makeSandbox();
    try {
      mkdirSync(sb.herdrHome, { recursive: true });
      const settingsPath = path.join(sb.herdrHome, "settings.json");
      writeFileSync(settingsPath, '{"layout":"main"}\n');

      // Resolve `ork` from PATH when `--ork` is omitted.
      const first = runInstall(sb.herdrHome, [], {
        PATH: `${sb.binDir}:${process.env.PATH || "/usr/bin:/bin"}`,
      });
      assert.equal(first.status, 0, first.stderr);
      assert.match(first.stdout, /install: mods\/ork\/main\.js/u);
      assert.match(first.stdout, /install: mods\/ork-pane\/shared\/resume\.js/u);
      assert.match(first.stdout, /install: mods\/ork-tabs\/shared\/sidebar\.js/u);
      assert.match(first.stdout, /install: layouts\/ork\.json/u);
      assert.match(first.stdout, /install: layouts\/ork\.svg/u);
      assert.equal(existsSync(path.join(sb.herdrHome, "layouts/ork.svg")), true);
      assert.equal(existsSync(path.join(sb.herdrHome, ".ork-manifest")), true);

      // A running Herdr docks a mod whose main.js it sees before its mod.json.
      const placed = [...first.stdout.matchAll(/^install: mods\/([^/]+)\/(.+)$/gmu)];
      const mods = new Set(placed.map(([, mod]) => mod));
      assert.ok(mods.size > 5);
      for (const mod of mods) {
        const files = placed.filter((entry) => entry[1] === mod).map((entry) => entry[2]);
        assert.equal(files[0], "mod.json", mod);
        assert.equal(files.at(-1), "main.js", mod);
      }

      // settings.json is untouched and layout is never selected.
      assert.equal(readFileSync(settingsPath, "utf8"), '{"layout":"main"}\n');

      // Installed ork-bin.js carries the resolved absolute path to ork.
      const orkBinJs = readFileSync(
        path.join(sb.herdrHome, "mods/ork/shared/ork-bin.js"),
        "utf8",
      );
      assert.ok(orkBinJs.includes(`export const ORK_BIN = "${sb.orkPath}";`), orkBinJs);

      // Running again with no changes writes nothing and prints no changes.
      const second = runInstall(sb.herdrHome, ["--ork", sb.orkPath]);
      assert.equal(second.status, 0, second.stderr);
      assert.equal(second.stdout.trim(), "");

      // Switching `--ork` to a new executable updates untouched ork-bin.js cleanly.
      const altOrk = path.join(sb.binDir, "ork2");
      writeFileSync(altOrk, "#!/bin/sh\nexit 0\n");
      chmodSync(altOrk, 0o755);
      const third = runInstall(sb.herdrHome, ["--ork", altOrk]);
      assert.equal(third.status, 0, third.stderr);
      assert.match(third.stdout, /update: mods\/ork\/shared\/ork-bin\.js/u);
      assert.ok(
        readFileSync(path.join(sb.herdrHome, "mods/ork/shared/ork-bin.js"), "utf8").includes(
          `export const ORK_BIN = "${altOrk}";`,
        ),
      );
    } finally {
      rmSync(sb.root, { recursive: true, force: true });
    }
  });

  it("preserves and names user-modified files and foreign files while updating the rest", () => {
    const sb = makeSandbox();
    try {
      mkdirSync(path.join(sb.herdrHome, "layouts"), { recursive: true });
      mkdirSync(path.join(sb.herdrHome, "mods/other-mod"), { recursive: true });
      // Pre-existing foreign file at a managed path + unrelated foreign mod.
      const foreignLayout = path.join(sb.herdrHome, "layouts/ork.json");
      writeFileSync(foreignLayout, '{"custom":"foreign-layout"}\n');
      const foreignMod = path.join(sb.herdrHome, "mods/other-mod/main.js");
      writeFileSync(foreignMod, "// coexisting custom mod\n");

      const first = runInstall(sb.herdrHome, ["--ork", sb.orkPath]);
      assert.equal(first.status, 0, first.stderr);
      assert.match(first.stdout, /keep foreign: layouts\/ork\.json/u);
      assert.equal(readFileSync(foreignLayout, "utf8"), '{"custom":"foreign-layout"}\n');
      assert.equal(existsSync(path.join(sb.herdrHome, "mods/ork/main.js")), true);

      // User modifies an installed managed file, while `--ork` changes so untouched files update.
      const editedPane = path.join(sb.herdrHome, "mods/ork-pane/main.js");
      writeFileSync(editedPane, "// user custom edit\n");

      const altOrk = path.join(sb.binDir, "ork-next");
      writeFileSync(altOrk, "#!/bin/sh\nexit 0\n");
      chmodSync(altOrk, 0o755);

      const check = runInstall(sb.herdrHome, ["--check", "--ork", altOrk]);
      assert.equal(check.status, 0, check.stderr);
      assert.match(check.stdout, /keep modified: mods\/ork-pane\/main\.js/u);
      assert.match(check.stdout, /keep foreign: layouts\/ork\.json/u);
      assert.match(check.stdout, /would update: mods\/ork\/shared\/ork-bin\.js/u);

      const update = runInstall(sb.herdrHome, ["--ork", altOrk]);
      assert.equal(update.status, 0, update.stderr);
      assert.match(update.stdout, /keep modified: mods\/ork-pane\/main\.js/u);
      assert.match(update.stdout, /update: mods\/ork\/shared\/ork-bin\.js/u);
      assert.equal(readFileSync(editedPane, "utf8"), "// user custom edit\n");

      // `--remove` removes only untouched files written by install.sh, keeping modified & foreign files.
      const remove = runInstall(sb.herdrHome, ["--remove"]);
      assert.equal(remove.status, 0, remove.stderr);
      assert.match(remove.stdout, /keep modified: mods\/ork-pane\/main\.js/u);
      assert.equal(existsSync(path.join(sb.herdrHome, "mods/ork/main.js")), false);
      assert.equal(readFileSync(editedPane, "utf8"), "// user custom edit\n");
      assert.equal(readFileSync(foreignLayout, "utf8"), '{"custom":"foreign-layout"}\n');
      assert.equal(readFileSync(foreignMod, "utf8"), "// coexisting custom mod\n");
    } finally {
      rmSync(sb.root, { recursive: true, force: true });
    }
  });

  it("never follows symbolic links at Herdr home, directory components, or leaf files", () => {
    const sb = makeSandbox();
    try {
      const outsideDir = path.join(sb.root, "outside-dir");
      mkdirSync(outsideDir, { recursive: true });
      const outsideFile = path.join(outsideDir, "secret.js");
      writeFileSync(outsideFile, "// outside file\n");

      // 1. Refuses symbolic link at HERDR_APP_HOME itself.
      const linkedHome = path.join(sb.root, "linked-home");
      symlinkSync(outsideDir, linkedHome);
      const refused = runInstall(linkedHome, ["--ork", sb.orkPath]);
      assert.notEqual(refused.status, 0);
      assert.equal(existsSync(path.join(outsideDir, "mods")), false);

      // 2. Skips a symlinked directory inside HERDR_APP_HOME without writing into outsideDir.
      mkdirSync(path.join(sb.herdrHome, "mods"), { recursive: true });
      symlinkSync(outsideDir, path.join(sb.herdrHome, "mods/ork-tabs"));
      const partial = runInstall(sb.herdrHome, ["--ork", sb.orkPath]);
      assert.equal(partial.status, 0, partial.stderr);
      assert.match(partial.stdout, /keep symlink: mods\/ork-tabs\/main\.js/u);
      assert.equal(existsSync(path.join(outsideDir, "main.js")), false);
      assert.equal(existsSync(path.join(sb.herdrHome, "mods/ork/main.js")), true);

      // 3. Replaces an installed file with a symlink and verifies neither update nor --remove follows it.
      const leafPath = path.join(sb.herdrHome, "mods/ork-pane/mod.json");
      rmSync(leafPath);
      symlinkSync(outsideFile, leafPath);

      const again = runInstall(sb.herdrHome, ["--ork", sb.orkPath]);
      assert.equal(again.status, 0, again.stderr);
      assert.match(again.stdout, /keep symlink: mods\/ork-pane\/mod\.json/u);
      assert.equal(lstatSync(leafPath).isSymbolicLink(), true);
      assert.equal(readFileSync(outsideFile, "utf8"), "// outside file\n");

      const removed = runInstall(sb.herdrHome, ["--remove"]);
      assert.equal(removed.status, 0, removed.stderr);
      assert.match(removed.stdout, /keep symlink: mods\/ork-pane\/mod\.json/u);
      assert.equal(lstatSync(leafPath).isSymbolicLink(), true);
      assert.equal(readFileSync(outsideFile, "utf8"), "// outside file\n");
    } finally {
      rmSync(sb.root, { recursive: true, force: true });
    }
  });
});
