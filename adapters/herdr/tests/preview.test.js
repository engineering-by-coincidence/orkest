import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createMockCx, getHerdrCalls, resetHerdrStubs } from "./helpers/herdr-stubs.js";

const { handleLink } = await import("../mods/ork-preview/link.js");
const { default: Preview } = await import("../mods/ork-preview/main.js");
const helper = fileURLToPath(new URL("../mods/ork-preview/fetch.sh", import.meta.url));

test("only clicked remote files use the originating terminal, independent of focus", async () => {
  const source = { machine: "box", cwd: "/project space" };
  const file = ".ork-preview.abcde12345/image.png";
  resetHerdrStubs({ exec: async () => ({ code: 0, stdout: file + " 800 400\n" }) });
  const link = { kind: "file", raw: "./shot.png:14:3", line: 14 };
  assert.equal(await handleLink({ link, source: { machine: null } }), "pass");
  assert.equal(await handleLink({ link: { kind: "file", raw: "file://another/x.png" }, source }), "pass");
  assert.equal(getHerdrCalls().exec.length, 0);
  assert.equal(await handleLink({ link, source }), "handled");
  assert.deepEqual(getHerdrCalls().exec[0].args.slice(1), ["box", "/project space", "./shot.png"]);
  assert.equal(getHerdrCalls().overlays[0].props.ratio, 2);
  resetHerdrStubs({ exec: async () => ({ code: 65 }) });
  await handleLink({ link: { kind: "file", raw: "file:///tmp/My%20Report.HTML" }, source });
  assert.equal(getHerdrCalls().exec[0].args.at(-1), "/tmp/My Report.HTML");
  assert.equal(getHerdrCalls().overlays.length, 0);
  assert.match(getHerdrCalls().notify[0].body, /8 MiB/);
});

test("HTML uses the platform opener on the wrapped copy and cleans up when dismissed", async () => {
  const file = ".ork-preview.abcde12345/report.html";
  for (const [platform, command] of [["linux", "xdg-open"], ["macos", "/usr/bin/open"]]) {
    resetHerdrStubs({ window: { platform }, isChecking: false, props: { file } });
    const view = new Preview(), cx = createMockCx();
    view.init({}, cx);
    await Promise.all(cx.spawned);
    assert.equal(getHerdrCalls().exec[0].cmd, command);
    assert.ok(getHerdrCalls().exec[0].args[0].endsWith("/" + file));
    await view.close();
    assert.equal(getHerdrCalls().exec[1].args.at(-1), file);
  }
});

test("transfer quotes paths, bounds output and embeds a report only inside a sandbox", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "ork preview "));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  writeFileSync(join(cwd, "hc"), '#!/bin/sh\n[ "$3" = box ] || exit 1\nshift 6\nexec "$@"\n', { mode: 0o700 });
  const fetch = (file) => spawnSync("/bin/sh", [helper, "box", cwd, file], {
    cwd, encoding: "utf8", env: { HOME: cwd, PATH: cwd + ":/usr/bin:/bin" },
  });
  const path = "a ' $(touch bad).htm";
  writeFileSync(join(cwd, path), '"><script>bad()</script>&');
  const report = fetch(path);
  assert.equal(report.status, 0, report.stderr);
  const text = readFileSync(join(cwd, report.stdout.trim()), "utf8");
  assert.match(text, /default-src 'none'/);
  assert.match(text, /<iframe sandbox .*&quot;&gt;&lt;script&gt;bad/);
  assert.doesNotMatch(text, /<script>/);
  assert.equal(existsSync(join(cwd, "bad")), false);
  writeFileSync(join(cwd, "bad.png"), "plain text");
  assert.equal(fetch("bad.png").status, 65);
  writeFileSync(join(cwd, "big.png"), Buffer.alloc(8388608));
  assert.equal(fetch("~/big.png").status, 65);
  const gif = Buffer.from("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==", "base64");
  writeFileSync(join(cwd, "tiny.gif"), gif);
  const result = fetch("./tiny.gif");
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(readFileSync(join(cwd, result.stdout.split(" ")[0])), gif);
});
