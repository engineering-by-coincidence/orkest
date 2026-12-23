// Repository invariants for `adapters/herdr`: layout references, installed ESM import-vs-export
// verification across every mod and shared file, Apache-2.0 attribution, naming rules, and limits.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

const BUILTIN_HERDR_MODS = new Set(["files", "changes"]);
const CHECKED_LINE_EXTS = new Set([".js", ".json", ".md", ".sh"]);

function walkFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkFiles(full));
    else if (entry.isFile()) out.push(full);
  }
  return out.sort();
}

function collectLayoutMods(node, mods = new Set()) {
  if (!node || typeof node !== "object") return mods;
  if (typeof node.mod === "string") mods.add(node.mod);
  if (node.content && typeof node.content === "object") collectLayoutMods(node.content, mods);
  if (node.pane && typeof node.pane === "object") collectLayoutMods(node.pane, mods);
  if (node.header && typeof node.header === "object") collectLayoutMods(node.header, mods);
  if (Array.isArray(node.children)) {
    for (const child of node.children) collectLayoutMods(child, mods);
  }
  if (node.bars && typeof node.bars === "object") {
    for (const bar of Object.values(node.bars)) collectLayoutMods(bar, mods);
  }
  return mods;
}

function stripCommentsPreserveStrings(source) {
  return source.replace(
    /\/\*[\s\S]*?\*\/|\/\/.*$|("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)/gmu,
    (match, strLit) => strLit ?? " ",
  );
}

function parseBraceNames(braceBody, pickImported) {
  return braceBody
    .split(",")
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const pieces = part.split(/\s+as\s+/u).map((s) => s.trim());
      return pickImported ? pieces[0] : pieces.at(-1);
    })
    .filter(Boolean);
}

export function extractModuleImports(source) {
  const clean = stripCommentsPreserveStrings(source);
  const requests = [];
  const importRe = /\bimport\s+([^;]+?)\s+from\s+["']([^"']+)["']/gu;
  for (const match of clean.matchAll(importRe)) {
    const clause = match[1].trim();
    const specifier = match[2];
    const symbols = [];
    const braceMatch = /\{([^}]*)\}/u.exec(clause);
    if (braceMatch) symbols.push(...parseBraceNames(braceMatch[1], true));
    const withoutBraces = clause.replace(/\{[^}]*\}/u, "").replace(/,/gu, " ").trim();
    if (withoutBraces && !withoutBraces.startsWith("*")) {
      const beforeStar = withoutBraces.split(/\*\s+as\b/u)[0].trim();
      if (beforeStar) symbols.push("default");
    }
    requests.push({ specifier, symbols });
  }
  const reExportRe = /\bexport\s*(\*|\{[^}]*\})\s*from\s*["']([^"']+)["']/gu;
  for (const match of clean.matchAll(reExportRe)) {
    const clause = match[1].trim();
    const specifier = match[2];
    const symbols =
      clause === "*" ? [] : parseBraceNames(clause.slice(1, -1), true);
    requests.push({ specifier, symbols });
  }
  return requests;
}

export function verifyStaticExportsMap(filesByPath) {
  const directCache = new Map();
  const parseDirect = (filePath) => {
    if (directCache.has(filePath)) return directCache.get(filePath);
    const clean = stripCommentsPreserveStrings(filesByPath.get(filePath) || "");
    const names = new Set();
    const starTargets = [];
    for (const m of clean.matchAll(/\bexport\s+default\b/gu)) {
      if (m) names.add("default");
    }
    const declRe = /\bexport\s+(?:async\s+)?(?:function|class|const|let|var)\s+([A-Za-z_$][\w$]*)/gu;
    for (const m of clean.matchAll(declRe)) names.add(m[1]);
    const listRe = /\bexport\s*\{([^}]*)\}(?:\s*from\s*["']([^"']+)["'])?/gu;
    for (const m of clean.matchAll(listRe)) {
      for (const exported of parseBraceNames(m[1], false)) names.add(exported);
    }
    for (const m of clean.matchAll(/\bexport\s*\*\s*from\s*["']([^"']+)["']/gu)) {
      starTargets.push(m[1]);
    }
    const info = { names, starTargets };
    directCache.set(filePath, info);
    return info;
  };

  const resolveExports = (filePath, seen = new Set()) => {
    if (seen.has(filePath)) return new Set();
    seen.add(filePath);
    const { names, starTargets } = parseDirect(filePath);
    const all = new Set(names);
    for (const spec of starTargets) {
      if (!spec.startsWith(".")) continue;
      const target = path.resolve(path.dirname(filePath), spec);
      for (const sym of resolveExports(target, seen)) {
        if (sym !== "default") all.add(sym);
      }
    }
    return all;
  };

  const errors = [];
  for (const [filePath, source] of filesByPath.entries()) {
    for (const { specifier, symbols } of extractModuleImports(source)) {
      if (!specifier.startsWith(".")) continue;
      const target = path.resolve(path.dirname(filePath), specifier);
      if (!filesByPath.has(target)) {
        errors.push(`${filePath} imports missing file ${specifier}`);
        continue;
      }
      const available = resolveExports(target);
      for (const sym of symbols) {
        if (!available.has(sym)) {
          errors.push(`${filePath} imports missing export '${sym}' from ${specifier}`);
        }
      }
    }
  }
  return errors;
}

describe("adapters/herdr layout, installed exports, license, naming, and limits", () => {
  it("verifies every installed import { ... } matches what the target module exports", async () => {
    const root = mkdtempSync(path.join(tmpdir(), "ork-herdr-exports-check-"));
    try {
      const herdrHome = path.join(root, "herdr-app");
      const binDir = path.join(root, "bin");
      mkdirSync(binDir, { recursive: true });
      const orkBin = path.join(binDir, "ork");
      writeFileSync(orkBin, "#!/bin/sh\nexit 0\n");
      chmodSync(orkBin, 0o755);

      const res = spawnSync("sh", [INSTALL_SH, "--ork", orkBin], {
        encoding: "utf8",
        env: { ...process.env, HERDR_APP_HOME: herdrHome },
      });
      assert.equal(res.status, 0, res.stderr);

      const installedJs = walkFiles(path.join(herdrHome, "mods")).filter((f) => f.endsWith(".js"));
      assert.ok(installedJs.length >= 25);

      const filesByPath = new Map(installedJs.map((f) => [f, readFileSync(f, "utf8")]));
      assert.deepEqual(verifyStaticExportsMap(filesByPath), []);

      // Prove the checker fails when a mod imports a non-existent export from `./shared/controller.js`.
      const ampActionsPath = path.join(herdrHome, "mods/ork-amp/amp-actions.js");
      const brokenMap = new Map(filesByPath);
      brokenMap.set(
        ampActionsPath,
        `${filesByPath.get(ampActionsPath)}\nimport { QUOTA_LIVE_READ } from "./shared/controller.js";\n`,
      );
      const detected = verifyStaticExportsMap(brokenMap);
      assert.equal(detected.length, 1);
      assert.match(detected[0], /QUOTA_LIVE_READ/u);

      // Also load every installed module via Node ESM and verify runtime export bindings.
      const loadedNamespaces = new Map();
      const loadTarget = async (specifier, fromFile) => {
        const key = specifier.startsWith(".")
          ? pathToFileURL(path.resolve(path.dirname(fromFile), specifier)).href
          : specifier;
        if (!loadedNamespaces.has(key)) loadedNamespaces.set(key, await import(key));
        return loadedNamespaces.get(key);
      };

      for (const [filePath, source] of filesByPath.entries()) {
        const rel = path.relative(herdrHome, filePath);
        await import(pathToFileURL(filePath).href);
        for (const { specifier, symbols } of extractModuleImports(source)) {
          const ns = await loadTarget(specifier, filePath);
          for (const sym of symbols) {
            assert.equal(
               sym in ns,
              true,
              `${rel} imports '${sym}' from '${specifier}', but target exports [${Object.keys(ns).join(", ")}]`,
            );
          }
        }
      }
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it("layouts/ork-amp.json names only mods, themes, and preview installed by install.sh", () => {
    const root = mkdtempSync(path.join(tmpdir(), "ork-herdr-layout-check-"));
    try {
      const herdrHome = path.join(root, "herdr-app");
      const binDir = path.join(root, "bin");
      mkdirSync(binDir, { recursive: true });
      const orkBin = path.join(binDir, "ork");
      writeFileSync(orkBin, "#!/bin/sh\nexit 0\n");
      chmodSync(orkBin, 0o755);

      const res = spawnSync("sh", [INSTALL_SH, "--ork", orkBin], {
        encoding: "utf8",
        env: { ...process.env, HERDR_APP_HOME: herdrHome },
      });
      assert.equal(res.status, 0, res.stderr);

      const layoutPath = path.join(herdrHome, "layouts/ork-amp.json");
      const layout = JSON.parse(readFileSync(layoutPath, "utf8"));
      assert.equal(layout.id, "root");
      assert.equal(existsSync(path.join(herdrHome, "layouts/ork-amp.svg")), true);

      const themeSpecs =
        typeof layout.theme === "string"
          ? [layout.theme]
          : [layout.theme?.dark, layout.theme?.light].filter(Boolean);
      assert.ok(themeSpecs.length >= 2);
      for (const themeName of themeSpecs) {
        assert.equal(
          existsSync(path.join(herdrHome, "themes", `${themeName}.json`)),
          true,
          `layout references uninstalled theme ${themeName}`,
        );
      }

      const referencedMods = collectLayoutMods(layout);
      if (typeof layout.toast === "string") referencedMods.add(layout.toast);
      else if (typeof layout.toast?.mod === "string") referencedMods.add(layout.toast.mod);
      assert.ok(referencedMods.has("ork-amp"));
      assert.ok(referencedMods.has("ork-amp-pane"));
      assert.ok(referencedMods.has("ork-amp-tabs"));
      assert.ok(referencedMods.has("ork-amp-side"));
      assert.ok(referencedMods.has("ork-amp-toast"));
      for (const modName of referencedMods) {
        if (BUILTIN_HERDR_MODS.has(modName)) continue;
        assert.equal(
          existsSync(path.join(herdrHome, "mods", modName, "mod.json")),
          true,
          `layout references uninstalled mod ${modName}`,
        );
      }

      assert.equal(referencedMods.has("ork-amp-deck"), false);
      assert.equal(existsSync(path.join(herdrHome, "mods/ork-amp-deck/main.js")), true);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it("includes LICENSE-APACHE, README coverage sentence, and 'changed' headers on derived files", () => {
    const licensePath = path.join(ADAPTER_DIR, "LICENSE-APACHE");
    assert.equal(existsSync(licensePath), true);
    assert.match(readFileSync(licensePath, "utf8"), /Apache License[\s\S]*Version 2\.0/u);

    const readme = readFileSync(path.join(ADAPTER_DIR, "README.md"), "utf8");
    assert.match(readme, /LICENSE-APACHE/u);
    assert.match(readme, /ork-amp-side/u);
    assert.match(readme, /ork-amp-deck/u);

    const derivedDirs = [
      path.join(ADAPTER_DIR, "mods/ork-tabs"),
      path.join(ADAPTER_DIR, "mods/ork-amp-tabs"),
      path.join(ADAPTER_DIR, "mods/ork-amp-side"),
    ];
    const derivedFiles = [
      path.join(ADAPTER_DIR, "shared/sidebar.js"),
      ...derivedDirs.flatMap((d) =>
        readdirSync(d)
          .filter((n) => n.endsWith(".js"))
          .map((n) => path.join(d, n)),
      ),
    ];
    for (const file of derivedFiles) {
      const head = readFileSync(file, "utf8").split("\n").slice(0, 5).join("\n");
      assert.match(head, /Apache-2\.0/u, `missing Apache-2.0 header in ${file}`);
      assert.match(head, /changed/iu, `missing 'changed' notice in ${file}`);
    }
  });

  it("keeps code/keys/paths free of 'orkest', preserves visible 'Orkest', and caps lines at 140 chars", () => {
    const allFiles = walkFiles(ADAPTER_DIR);

    for (const file of allFiles) {
      const rel = path.relative(ADAPTER_DIR, file);
      const content = readFileSync(file, "utf8");

      if (CHECKED_LINE_EXTS.has(path.extname(file))) {
        const lines = content.split("\n");
        for (let i = 0; i < lines.length; i++) {
          assert.ok(
            lines[i].length <= 140,
            `${rel}:${i + 1} exceeds 140 characters (${lines[i].length})`,
          );
        }
      }

      if (path.basename(file) === "amp-invariants.test.js") continue;
      assert.doesNotMatch(rel, /orkest/iu, `path must not contain orkest: ${rel}`);
      assert.doesNotMatch(content, /\/Users\//u, `machine path leaked in ${rel}`);

      if (file.endsWith(".js")) {
        const withoutLiteralsAndComments = content
          .replace(
            /\/\*[\s\S]*?\*\/|\/\/.*$|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`/gmu,
            " ",
          )
          .replace(/\/Orkest\/[dgimsuvy]*/gu, " ");
        assert.doesNotMatch(
          withoutLiteralsAndComments,
          /orkest/iu,
          `JS identifier mentions orkest in ${rel}`,
        );

        for (const pattern of [
          /\.id\(\s*["'`]([^"'`]*orkest[^"'`]*)["'`]/giu,
          /\b(?:shared|setShared)\(\s*["'`]([^"'`]*orkest[^"'`]*)["'`]/giu,
          /localStorage\.\w+\(\s*["'`]([^"'`]*orkest[^"'`]*)["'`]/giu,
          /\brun\(\s*["'`]([^"'`]*orkest[^"'`]*)["'`]/giu,
          /mods\/[^"'`\s]*orkest/giu,
        ]) {
          const hit = pattern.exec(content);
          assert.equal(hit, null, `key/id/command/path mentions orkest in ${rel}: ${hit?.[0]}`);
        }
      }
    }

    const modJson = JSON.parse(
      readFileSync(path.join(ADAPTER_DIR, "mods/ork-amp/mod.json"), "utf8"),
    );
    assert.equal(modJson.name, "Herdr Amp Orkest");
    assert.ok(
      modJson.palette.some((p) => p.title.includes("Orkest") && p.words.includes("orkest")),
    );
    const tabsRender = readFileSync(
      path.join(ADAPTER_DIR, "mods/ork-amp-tabs/tabs-render.js"),
      "utf8",
    );
    assert.ok(tabsRender.includes('"Orkest"'));
  });
});
