// Pure unit tests for Winamp palette synthesis, theme detection, shared pane model,
// structured VFD quota windows, model-pool matching, remote isolation, and shared quota/wallets.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

import {
  AMP_THEME_KEY,
  AMP_PHOSPHOR_KEY,
  AMP_PHOSPHOR_PRESETS,
  ampMonoFont,
  ampPalette,
  ampThemeKey,
  inkOn,
  isAmpLayoutActive,
  isAmpThemeName,
  luma,
  mix,
  publishAmpTheme,
  resolveAmpPalette,
  resolveAmpTokens,
  rgbOf,
} from "../shared/amp-palette.js";
import { isRemoteTerminal } from "../shared/identity.js";
import { isAgentPane, paneContext, resolvePaneStatus } from "../shared/pane-model.js";
import {
  balanceEditor,
  latestBalance,
  normalizeApiUsage,
  normalizeQuotaAccounts,
  parseBalanceReading,
  walletBalance,
} from "../shared/quota.js";
import {
  activeUsage,
  paneUsage,
  poolCountsFor,
  remoteUsage,
  terminalUsage,
} from "../shared/quota-live.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const THEMES_DIR = path.resolve(TEST_DIR, "../themes");

function loadTheme(name) {
  return JSON.parse(readFileSync(path.join(THEMES_DIR, `${name}.json`), "utf8")).colors;
}

describe("amp-palette pure functions and theme recognition", () => {
  it("synthesizes Winamp palettes for silver, subtle, amber, and all phosphor presets", () => {
    const silver = loadTheme("ork-amp-silver");
    const subtle = loadTheme("ork-amp-subtle");
    const amber = loadTheme("ork-amp-amber");

    const pSilver = ampPalette(silver);
    const pSubtle = ampPalette(subtle);
    const pAmber = ampPalette(amber);
    assert.equal(pSilver.isLight, true);
    assert.equal(pSubtle.isLight, false);
    assert.equal(pAmber.isLight, false);
    assert.ok(luma(pSilver.barTop) > luma(pSubtle.barTop));

    for (const presetId of Object.keys(AMP_PHOSPHOR_PRESETS)) {
      const p = ampPalette(subtle, presetId);
      assert.match(p.lcdPhosphor, /^#[0-9a-f]{6}$/iu);
      assert.match(p.lcdPeak, /^#[0-9a-f]{6}$/iu);
      assert.equal(p.effortTiers.length, 8);
    }

    assert.notEqual(
      ampPalette(subtle, "default").lcdPhosphor,
      ampPalette(subtle, "cyan").lcdPhosphor,
    );
    assert.notEqual(ampThemeKey(subtle, {}, "default"), ampThemeKey(subtle, {}, "ice"));

    assert.deepEqual(rgbOf("#102030"), [16, 32, 48]);
    assert.equal(mix("#000000", "#ffffff", 0.5), "#808080");
    assert.equal(inkOn("#ffffff"), "#000000");
    assert.equal(inkOn("#0c1118"), "#ffffff");

    const bus = new Map();
    const published = publishAmpTheme(
      silver,
      { font_family: "JetBrains Mono" },
      (k) => bus.get(k),
      (k, v) => bus.set(k, v),
    );
    assert.equal(published.palette.isLight, true);
    assert.equal(
      resolveAmpPalette(silver, { font_family: "JetBrains Mono" }, (k) => bus.get(k)),
      published.palette,
    );
    assert.ok(resolveAmpTokens((k) => bus.get(k)).header);
    assert.equal(
      ampMonoFont({ font_family: "JetBrains Mono" }, (k) => bus.get(k)),
      "JetBrains Mono",
    );

    bus.set(AMP_PHOSPHOR_KEY, "amber");
    const amberResolved = resolveAmpPalette(
      silver,
      { font_family: "JetBrains Mono" },
      (k) => bus.get(k),
    );
    assert.notEqual(amberResolved.lcdPhosphor, published.palette.lcdPhosphor);
  });

  it("refreshes cached effort colors when a running window has fewer levels", () => {
    const theme = loadTheme("ork-amp-subtle");
    const bus = new Map();
    const read = (k) => bus.get(k);
    const publish = () => publishAmpTheme(theme, {}, read, (k, v) => bus.set(k, v));
    const current = publish();
    const old = structuredClone(read(AMP_THEME_KEY));
    old.palette.effortTiers.length = 4;
    bus.set(AMP_THEME_KEY, old);
    assert.deepEqual(resolveAmpPalette(theme, {}, read).effortTiers, current.palette.effortTiers);
    publish();
    assert.deepEqual(read(AMP_THEME_KEY).palette.effortTiers, current.palette.effortTiers);
  });

  it("recognizes ork-amp-silver, ork-amp-subtle, ork-amp-amber, and ork-amp layouts", () => {
    for (const name of ["ork-amp-silver", "ork-amp-subtle", "ork-amp-amber", "winamp-silver"]) {
      assert.equal(isAmpThemeName(name), true, `expected ${name} to be recognized`);
    }
    assert.equal(isAmpThemeName("default-dark"), false);
    assert.equal(isAmpThemeName(""), false);

    assert.equal(isAmpLayoutActive({ id: "root", theme: "ork-amp-amber" }), true);
    assert.equal(
      isAmpLayoutActive({
        id: "root",
        theme: { dark: "ork-amp-subtle", light: "ork-amp-silver" },
      }),
      true,
    );
    assert.equal(
      isAmpLayoutActive({ id: "root", children: [{ id: "bar", mod: "ork-amp-tabs" }] }),
      true,
    );
    assert.equal(
      isAmpLayoutActive({
        id: "root",
        theme: "default",
        children: [{ id: "bar", mod: "ork-tabs" }],
      }),
      false,
    );
  });
});

describe("shared pane-model, structured quota windows, remote isolation, and wallets", () => {
  it("prioritizes ork.state=working over paneStatus=idle in shared resolvePaneStatus", () => {
    assert.equal(resolvePaneStatus("idle", "working"), "working");
    assert.equal(resolvePaneStatus("idle", "asking"), "blocked");
    assert.equal(resolvePaneStatus("working", "idle"), "working");
    assert.equal(resolvePaneStatus("done", "idle"), "done");
    assert.equal(resolvePaneStatus("", "interrupted"), "idle");

    assert.equal(isAgentPane({ program: { shell: true } }, { "ork.session": "s1" }), false);
    assert.equal(isAgentPane({ program: { agent: false } }, { "ork.run": "4" }), true);

    const ctx = paneContext(
      { pane: "p1", terminal: "t1", program: { shell: true }, app: "claude" },
      { pane: "p2" },
      [
        { address: "t1", state: "live", labels: { "ork.session": "s1", "ork.name": "mars-a1" } },
        {
          address: "t2",
          parent: "t1",
          state: "live",
          program: { agent: true, name: "Claude" },
          labels: { "ork.session": "s1" },
        },
      ],
    );
    assert.equal(ctx.paneInfo.terminal, "t2");
    assert.equal(ctx.liveTerm.labels["ork.name"], "mars-a1");
  });

  it("keeps the resumed conversation in an unfocused header when Herdr reports only the shell", () => {
    const source = { terminal: "t1", pane: "p1", program: { shell: true }, app: null };
    const host = { address: "t1", labels: { "ork.session": "s", "ork.harness": "claude-code" } };
    const child = { address: "t2", parent: "t1", state: "live", labels: { "ork.session": "s" },
      program: { agent: true }, report: { app: "claude-code" } };
    const shown = (terms, focused = { pane: "p2" }) => paneContext(source, focused, [host, ...terms]).paneInfo.terminal;
    assert.equal(shown([child]), "t2");
    assert.equal(shown([child], { pane: "p1", shown: null }), "t1");
    assert.equal(paneContext(source, null, [host, child], [{ terminal: "t2" }]).paneInfo.terminal, "t1");
    assert.equal(shown([{ ...child, state: "finished" }]), "t1");
    assert.equal(shown([{ ...child, report: { app: "codex" } }]), "t1");
    assert.equal(shown([{ ...child, parent: "t3" }]), "t1");
    assert.equal(shown([child, { ...child, address: "t3" }]), "t1");
  });

  it("emits structured windows on percentage readings without string re-parsing", () => {
    const nowSec = 1_780_000_000;
    const nowMs = nowSec * 1000;
    const quotaData = {
      accounts: [
        {
          harness: "claude-code",
          account: "/u/.claude",
          name: "Claude Code",
          read: nowSec - 10,
          pools: [
            {
              name: null,
              windows: [
                { name: "5h", minutes: 300, left: 82, resets: nowSec + 7200 + 840 },
                { name: "7d", minutes: 10_080, left: 14, resets: nowSec + 86_400 * 3 },
              ],
            },
          ],
        },
      ],
    };
    const term = {
      address: "t1",
      labels: { "ork.harness": "claude-code", "ork.model": "claude-sonnet-4-6" },
    };
    const reading = activeUsage(term, quotaData, null, nowMs);
    assert.equal(reading.stale, false);
    assert.deepEqual(reading.windows, [
      { unit: "2h 14m", period: "5h", pct: 82 },
      { unit: "3d", period: "7d", pct: 14 },
    ]);

    const remote = remoteUsage(
      {
        "ork.harness": "codex",
        "ork.quota": JSON.stringify({
          read: nowSec - 30,
          windows: [{ name: "5h", minutes: 300, left: 64.9, resets: nowSec + 7200 }],
        }),
      },
      nowMs,
    );
    assert.equal(remote.stale, false);
    assert.deepEqual(remote.windows, [{ unit: "2h", period: "5h", pct: 64 }]);

    // A working session elsewhere asks again after ten minutes, so its label is not old before that.
    const readMinutesAgo = (minutes) =>
      remoteUsage(
        {
          "ork.harness": "codex",
          "ork.quota": JSON.stringify({
            read: nowSec - minutes * 60,
            windows: [{ name: "weekly", minutes: 10_080, left: 45, resets: nowSec + 86_400 }],
          }),
        },
        nowMs,
      );
    assert.equal(readMinutesAgo(12).label, "1d 45% left");
    assert.equal(readMinutesAgo(16).label, "Stale · 1d 45% left");
  });

  it("matches unnamed pools always and named pools when a word of the name is in the model", () => {
    assert.equal(poolCountsFor(null, "gpt-6-astra"), true);
    assert.equal(poolCountsFor("", "claude-opus-4-6"), true);
    assert.equal(poolCountsFor("   ", ""), true);
    assert.equal(poolCountsFor("Sonnet only", "claude-sonnet-4-6"), true);
    assert.equal(poolCountsFor("Sonnet only", "claude-opus-4-6"), false);
    assert.equal(poolCountsFor("Flash and Pro", "gemini-3.1-pro-high"), true);
    assert.equal(poolCountsFor("Haiku or Sonnet", "openrouter/deepseek/coder"), false);
    assert.equal(poolCountsFor("Sonnet only", ""), false);
  });

  it("detects remote terminals by machine field or machine/tN address", () => {
    assert.equal(isRemoteTerminal({ machine: "devbox", address: "t1" }), true);
    assert.equal(isRemoteTerminal({ machine: null, address: "devbox/t4" }), true);
    assert.equal(isRemoteTerminal({ terminal: "gpu-host/t2" }), true);
    assert.equal(isRemoteTerminal({ machine: null, address: "t9", terminal: "t9" }), false);
  });

  it("normalizes Kiro credits.parts[], Codex banked_resets, and OpenRouter spent/spent_month", () => {
    const nowSec = 1_780_000_000;
    const nowMs = nowSec * 1000;
    const payload = {
      accounts: [
        {
          harness: "kiro",
          account: "kiro-work",
          name: "Kiro",
          read: nowSec - 20,
          pools: [],
          credits: {
            left: 420,
            currency: null,
            parts: [
              { name: "Monthly tier", left: 300, expires: nowSec + 86_400 * 10 },
              { name: "Bonus pack", left: 120, expires: null },
            ],
          },
        },
        {
          harness: "codex",
          account: "codex-main",
          name: "Codex",
          read: nowSec - 10,
          banked_resets: 2,
          pools: [
            {
              name: null,
              windows: [{ name: "5h", minutes: 300, left: 55, resets: nowSec + 3600 }],
            },
          ],
          credits: null,
        },
        {
          harness: "opencode",
          account: "or-key",
          name: "OpenRouter",
          read: nowSec - 15,
          pools: [],
          credits: {
            left: 19.25,
            currency: "USD",
            spent_month: 12.4,
            spent: 148.05,
          },
        },
      ],
    };

    const rows = normalizeQuotaAccounts(payload, nowMs);
    const kiro = rows.find((r) => r.accountId === "kiro-work" && r.isCredits);
    assert.ok(kiro);
    assert.equal(kiro.details[0], "Monthly tier: 300 cr left · expires in 10d");
    assert.equal(kiro.details[1], "Bonus pack: 120 cr left");

    assert.equal(rows.filter((r) => r.accountId === "codex-main" && r.isCredits).length, 0);
    const codexPool = rows.find((r) => r.accountId === "codex-main" && !r.isCredits);
    assert.equal(codexPool.bankedResets, 2);

    const spend = normalizeApiUsage(payload);
    assert.deepEqual(
      spend.map((s) => [s.label, s.period, s.amount]),
      [
        ["OpenRouter", "All time", "USD 148.05"],
        ["OpenRouter", "Month to date", "USD 12.40"],
      ],
    );
  });

  it("filters active pane quota by model pool and isolates remote terminals from local readings", () => {
    const nowSec = 1_780_000_000;
    const nowMs = nowSec * 1000;
    const quotaData = {
      accounts: [
        {
          harness: "claude-code",
          account: "/u/.claude",
          name: "Claude Code",
          read: nowSec - 10,
          pools: [
            {
              name: null,
              windows: [{ name: "7d", minutes: 10_080, left: 70, resets: nowSec + 100_000 }],
            },
            {
              name: "Sonnet only",
              windows: [{ name: "7d", minutes: 10_080, left: 30, resets: nowSec + 100_000 }],
            },
          ],
        },
      ],
    };

    const opusTerm = {
      address: "t1",
      labels: { "ork.harness": "claude-code", "ork.model": "claude-opus-4-6" },
    };
    assert.match(activeUsage(opusTerm, quotaData, null, nowMs).label, /70% left/u);

    const sonnetTerm = {
      address: "t2",
      labels: { "ork.harness": "claude-code", "ork.model": "claude-sonnet-4-6" },
    };
    assert.match(activeUsage(sonnetTerm, quotaData, null, nowMs).label, /30% left/u);

    const remoteNoQuota = {
      address: "box/t1",
      machine: "box",
      labels: { "ork.harness": "claude-code", "ork.model": "claude-sonnet-4-6", "ork.run": "3" },
    };
    assert.equal(activeUsage(remoteNoQuota, quotaData, null, nowMs).label, "Remote · unavailable");
    assert.equal(
      terminalUsage({ fuelStrip: [] }, "box/t1", remoteNoQuota, "claude-code", "sonnet", nowMs)
        .label,
      "Remote · unavailable",
    );

    const strip = [
      {
        accountId: "/u/.claude",
        provider: "Claude",
        label: "Claude Code",
        poolName: "",
        windowLabel: "7d",
        pct: 72,
        isRemaining: true,
        fetchedAt: nowMs - 5000,
      },
      {
        accountId: "/u/.claude",
        provider: "Claude",
        label: "Claude Code · Sonnet",
        poolName: "Sonnet",
        windowLabel: "7d",
        pct: 25,
        isRemaining: true,
        fetchedAt: nowMs - 5000,
      },
    ];
    assert.match(paneUsage(strip, "claude-code", "claude-opus-4-6", nowMs).label, /72% left/u);
    assert.match(paneUsage(strip, "claude-code", "claude-sonnet-4-6", nowMs).label, /25% left/u);
  });

  it("parses and estimates manual prepaid API wallet balances", () => {
    assert.equal(parseBalanceReading("25.50", "USD"), "USD 25.50");
    assert.equal(parseBalanceReading("$14", "CAD"), "CAD 14");
    assert.equal(parseBalanceReading("€19.95", "USD"), "EUR 19.95");
    assert.equal(parseBalanceReading("USD 10 CAD", "USD"), null);

    const older = { amount: "USD 10.00", at: "2026-10-01T00:00:00Z", date: "2026-10-01" };
    const newer = { amount: "USD 20.00", at: "2026-10-02T00:00:00Z", date: "2026-10-02" };
    assert.equal(latestBalance(older, newer), newer);
    assert.deepEqual(balanceEditor(newer), { currency: "USD", amount: "20.00" });
    assert.equal(walletBalance(newer).amount, "USD 20.00");
  });
});
