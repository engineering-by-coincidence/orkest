// Pure unit tests for `adapters/herdr/shared/{quota,quota-live}.js`.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  balanceEditor,
  creditLabels,
  latestBalance,
  newestAccountReadMs,
  normalizeApiUsage,
  normalizeQuotaAccounts,
  parseBalanceReading,
  quotaWindow,
  usageSummary,
  walletBalance,
  windowHasPassedReset,
} from "../shared/quota.js";
import {
  activeUsage,
  paneUsage,
  poolCountsFor,
  remoteUsage,
  terminalUsage,
} from "../shared/quota-live.js";

it("writes amounts the same in an engine without Intl, such as the one of Herdr", (t) => {
  t.mock.method(Number.prototype, "toLocaleString", function plain() {
    return String(this);
  });
  assert.equal(creditLabels({ left: 30_759.432_903_25 }).text, "30,759.43 cr");
  assert.equal(creditLabels({ left: 1_250_000 }).text, "1,250,000 cr");
  assert.equal(creditLabels({ left: 18_617.6 }).text, "18,617.6 cr");
  assert.equal(creditLabels({ left: 44.353_971, currency: "USD" }).text, "USD 44.35");
  assert.equal(creditLabels({ left: -1200, currency: "USD" }).text, "USD -1,200.00");
});

describe("ork quota normalization, passed resets, and credits", () => {
  const nowSec = 1_700_010_000;
  const nowMs = nowSec * 1000;

  it("treats windows whose resets passed since read as awaiting refresh, not used up", () => {
    assert.equal(windowHasPassedReset(nowSec - 60, nowSec - 300, nowMs), true);
    assert.equal(windowHasPassedReset(nowSec + 600, nowSec - 60, nowMs), false);

    const rows = normalizeQuotaAccounts(
      {
        accounts: [
          {
            harness: "claude-code",
            account: "/home/u/.claude",
            name: "Claude Code",
            read: nowSec - 600,
            problem: null,
            pools: [
              {
                name: null,
                windows: [
                  { name: "5h", minutes: 300, left: 0.0, resets: nowSec - 30, pace: null },
                  { name: "7d", minutes: 10_080, left: 72.0, resets: nowSec + 86_400, pace: 18.4 },
                ],
              },
            ],
            credits: null,
          },
        ],
      },
      nowMs,
    );

    assert.equal(rows.length, 1);
    assert.equal(rows[0].fiveHour, null);
    assert.equal(rows[0].stale, "Reset awaiting refresh");
    assert.equal(rows[0].weekly, 72);
    assert.equal(rows[0].surplusPts, 18);
    assert.equal(rows[0].expiringSoon, true);

    const summary = usageSummary(
      {
        quotaAccounts: rows,
        quotaUpdatedAt: "12/23 · 15:00",
        quotaFetchedAtMs: (nowSec - 60) * 1000,
      },
      nowMs,
    );
    assert.deepEqual(summary, { label: "Reset pending", warning: true });
  });

  it("separates OpenRouter USD API balances from Kiro credits and ignores zero Codex placeholder credits", () => {
    const payload = {
      accounts: [
        {
          harness: "codex",
          account: "/home/u/.codex",
          name: "Codex",
          plan: "pro",
          read: nowSec - 20,
          pools: [
            {
              name: null,
              windows: [{ name: "5h", minutes: 300, left: 84, resets: nowSec + 3600 }],
            },
          ],
          credits: { left: 0.0, currency: null, unlimited: false, resets: null },
          banked_resets: 2,
        },
        {
          harness: "opencode",
          account: "OPENROUTER_API_KEY",
          name: "OpenRouter",
          read: nowSec - 20,
          pools: [],
          credits: {
            left: 18.5,
            spent: 4.25,
            spent_month: 1.5,
            currency: "USD",
            unlimited: false,
            resets: null,
          },
        },
        {
          harness: "kiro",
          account: "/home/u/.kiro",
          name: "Kiro",
          plan: "Kiro Pro",
          read: nowSec - 20,
          pools: [],
          credits: {
            left: 320,
            currency: null,
            unlimited: false,
            resets: nowSec + 86_400 * 10,
            parts: [
              { name: "Monthly plan", left: 250, expires: null },
              { name: "Bonus credits", left: 70, expires: nowSec + 86_400 * 14 },
            ],
          },
        },
      ],
    };

    const rows = normalizeQuotaAccounts(payload, nowMs);
    assert.equal(rows.length, 3);
    assert.equal(rows.filter((r) => r.harness === "codex" && r.isCredits).length, 0);
    assert.equal(rows.find((r) => r.harness === "codex").bankedResets, 2);

    const openRouter = rows.find((r) => r.harness === "opencode");
    assert.equal(openRouter.isCredits, true);
    assert.equal(openRouter.isApiWallet, true);
    assert.equal(openRouter.creditsText, "USD 18.50");
    assert.deepEqual(openRouter.details, []);
    assert.equal(openRouter.bankedResets, null);

    const kiro = rows.find((r) => r.harness === "kiro");
    assert.equal(kiro.isCredits, true);
    assert.equal(kiro.isApiWallet, false);
    assert.equal(kiro.creditsText, "320 cr");
    assert.equal(kiro.details.length, 3);
    assert.match(kiro.details[0], /^Plan resets /u);
    assert.equal(kiro.details[1], "Monthly plan: 250 cr left");
    assert.equal(kiro.details[2], "Bonus credits: 70 cr left · expires in 14d");

    const spend = normalizeApiUsage(payload);
    assert.equal(spend.length, 2);
    assert.deepEqual(
      spend.map((item) => ({ amount: item.amount, period: item.period, source: item.source })),
      [
        { amount: "USD 4.25", period: "All time", source: "Provider API" },
        { amount: "USD 1.50", period: "Month to date", source: "Provider API" },
      ],
    );

    // All three optional fields (`parts`, `spent`, `spent_month`, `banked_resets`) can be missing.
    const minimalPayload = {
      accounts: [
        {
          harness: "kiro",
          account: "/home/u/.kiro",
          name: "Kiro",
          read: nowSec - 10,
          pools: [],
          credits: { left: 40, currency: null, unlimited: false, resets: null },
        },
        {
          harness: "opencode",
          account: "OPENROUTER_API_KEY",
          name: "OpenRouter",
          read: nowSec - 10,
          pools: [],
          credits: { left: 9, spent_month: 2.1, currency: "USD", unlimited: false, resets: null },
        },
      ],
    };
    const minimalRows = normalizeQuotaAccounts(minimalPayload, nowMs);
    assert.deepEqual(minimalRows[0].details, []);
    assert.equal(minimalRows[0].bankedResets, null);
    assert.deepEqual(
      normalizeApiUsage(minimalPayload).map((item) => [item.amount, item.period]),
      [["USD 2.10", "Month to date"]],
    );

    assert.equal(creditLabels({ left: 0.004, currency: "USD" }).text, "USD <0.01");
    assert.equal(creditLabels({ unlimited: true }).text, "Unlimited");
  });

  it("parses manual balance readings, picks newer external readings, and formats wallet status", () => {
    assert.equal(parseBalanceReading("0"), "USD 0");
    assert.equal(parseBalanceReading("cad 12.40"), "CAD 12.40");
    assert.equal(parseBalanceReading("$12.50", "CAD"), "CAD 12.50");
    assert.equal(parseBalanceReading("€8.25"), "EUR 8.25");
    assert.equal(parseBalanceReading("USD 25 CAD"), null);
    assert.equal(parseBalanceReading(""), null);

    const reading = { amount: "CAD 25.00", date: "2026-12-23", at: "2026-12-23T12:00:00Z" };
    assert.deepEqual(balanceEditor(reading), { currency: "CAD", amount: "25.00" });
    assert.deepEqual(walletBalance(reading), {
      amount: "CAD 25.00",
      status: "Manual",
      detail: "2026-12-23",
    });

    const external = { amount: "CAD 30.00", date: "2026-12-23", at: "2026-12-23T14:00:00Z" };
    assert.deepEqual(latestBalance(reading, external), external);
    assert.equal(
      newestAccountReadMs({ accounts: [{ read: 100 }, { read: null }, { read: 250 }] }),
      250_000,
    );
  });

  it("distinguishes missing, out, low, and expired quotaWindow cells", () => {
    assert.equal(quotaWindow(null, true, "", null, nowMs).status, "No data");
    assert.equal(quotaWindow(0, true, "", nowMs + 60_000, nowMs).status, "Out");
    assert.equal(quotaWindow(12, true, "", nowMs + 60_000, nowMs).status, "Low");
    assert.equal(quotaWindow(0, true, "", nowMs - 1000, nowMs).status, "Awaiting refresh");
  });
});

describe("session-to-account activeUsage and remote ork.quota labels", () => {
  const nowSec = 1_700_010_000;
  const nowMs = nowSec * 1000;

  const multiClaudeQuota = {
    accounts: [
      {
        harness: "claude-code",
        account: "/home/u/.claude",
        name: "Claude Code",
        read: nowSec - 30,
        pools: [
          {
            name: null,
            windows: [
              { name: "5h", minutes: 300, left: 65, resets: nowSec + 7200 },
              { name: "7d", minutes: 10_080, left: 80, resets: nowSec + 172_800 },
            ],
          },
          {
            name: "Sonnet",
            windows: [{ name: "7d", minutes: 10_080, left: 40, resets: nowSec + 172_800 }],
          },
        ],
      },
      {
        harness: "claude-code",
        account: "/home/u/.claude-personal",
        name: "Claude Code (personal)",
        read: nowSec - 30,
        pools: [
          {
            name: null,
            windows: [{ name: "5h", minutes: 300, left: 10, resets: nowSec + 3600 }],
          },
        ],
      },
    ],
  };

  it("matches a session to its exact account and model-relevant pool, and copes when account is missing", () => {
    const personalTerm = {
      address: "t1",
      labels: {
        "ork.session": "s-personal",
        "ork.harness": "claude-code",
        "ork.model": "claude-opus-4-6",
      },
    };
    const statusWithAccount = {
      sessions: [{ id: "s-personal", harness: "claude-code", account: "/home/u/.claude-personal" }],
    };
    const personal = activeUsage(personalTerm, multiClaudeQuota, statusWithAccount, nowMs);
    assert.equal(personal.label, "1h 10% left");
    assert.equal(personal.warning, true);

    const sonnetTerm = {
      address: "t2",
      labels: {
        "ork.session": "s-work",
        "ork.harness": "claude-code",
        "ork.model": "claude-sonnet-4-6",
      },
    };
    const statusWithoutAccount = {
      sessions: [{ id: "s-work", harness: "claude-code", home: null }],
    };
    const workSonnet = activeUsage(sonnetTerm, multiClaudeQuota, statusWithoutAccount, nowMs);
    assert.equal(workSonnet.label, "2h 65% · 2d 40% left");
    assert.equal(workSonnet.warning, false);

    // Ambiguous multi-account without session info refuses to guess.
    const unknownTerm = {
      address: "t3",
      labels: { "ork.session": "unlisted", "ork.harness": "claude-code" },
    };
    assert.equal(activeUsage(unknownTerm, multiClaudeQuota, { sessions: [] }, nowMs).label, "Unavailable");
  });

  it("matches pools by Pool::counts_for without harness guesses so Fable models show the Fable window", () => {
    assert.equal(poolCountsFor(null, "claude-opus-4-6"), true);
    assert.equal(poolCountsFor("", ""), true);
    assert.equal(poolCountsFor("Fable", "claude-fable-5"), true);
    assert.equal(poolCountsFor("Fable", "claude-opus-4-6"), false);
    assert.equal(poolCountsFor("Fable", ""), false);
    assert.equal(poolCountsFor("Gemini Models", "gemini-4-carbon-high"), true);
    assert.equal(poolCountsFor("Gemini Models", "claude-sonnet-4-6"), false);
    assert.equal(poolCountsFor("Claude & GPT-OSS", "claude-sonnet-4-6"), true);
    assert.equal(poolCountsFor("Claude & GPT-OSS", "gpt-oss-120b-medium"), true);
    assert.equal(poolCountsFor("Claude & GPT-OSS", "gpt-6-sol"), false);
    assert.equal(poolCountsFor("GPT-5.3-Codex-Spark", "gpt-5.3-codex-spark"), true);
    assert.equal(poolCountsFor("GPT-5.3-Codex-Spark", "gpt-6-sol"), false);

    const fableQuota = {
      accounts: [
        {
          harness: "claude-code",
          account: "/home/u/.claude",
          name: "Claude Code",
          read: nowSec - 20,
          pools: [
            {
              name: null,
              windows: [{ name: "5h", minutes: 300, left: 60, resets: nowSec + 7200 }],
            },
            {
              name: "Fable",
              windows: [{ name: "weekly", minutes: 10_080, left: 82, resets: nowSec + 172_800 }],
            },
            {
              name: "Sonnet",
              windows: [{ name: "weekly", minutes: 10_080, left: 25, resets: nowSec + 172_800 }],
            },
          ],
        },
      ],
    };
    const fableTerm = {
      address: "t-fable",
      labels: { "ork.session": "s-fable", "ork.harness": "claude-code", "ork.model": "claude-fable-5" },
    };
    const status = { sessions: [{ id: "s-fable", harness: "claude-code", account: "/home/u/.claude" }] };
    assert.equal(activeUsage(fableTerm, fableQuota, status, nowMs).label, "2h 60% · 2d 82% left");

    // Pane fallback also selects the Fable 7d pool rather than Sonnet or the 5h-only row.
    const mkStrip = (accountId, provider, label, poolName, windowLabel, countdown, pct, resetSec) => ({
      accountId,
      provider,
      label,
      poolName,
      windowLabel,
      countdown,
      pct,
      fetchedAt: nowMs - 20_000,
      resetAt: resetSec * 1000,
      isRemaining: true,
      isCredits: false,
    });
    const strip = [
      mkStrip("/home/u/.claude", "Claude", "Claude Code", "", "5h", "2h", 60, nowSec + 7200),
      mkStrip("/home/u/.claude", "Claude", "Claude Code · Fable", "Fable", "7d", "2d", 82, nowSec + 172_800),
      mkStrip("/home/u/.claude", "Claude", "Claude Code · Sonnet", "Sonnet", "7d", "2d", 25, nowSec + 172_800),
    ];
    assert.equal(paneUsage(strip, "claude-code", "claude-fable-5", nowMs).label, "2d 82% left");

    // When an account has only named pools and none matches the model, no harness fallback guesses one.
    const agyNamedOnly = {
      accounts: [
        {
          harness: "antigravity",
          account: "/home/u/.agy",
          name: "Antigravity",
          read: nowSec - 20,
          pools: [{ name: "Gemini Models", windows: [{ name: "5h", minutes: 300, left: 90, resets: nowSec + 3600 }] }],
        },
      ],
    };
    const claudeOnAgy = {
      address: "t-agy",
      labels: { "ork.session": "s-agy", "ork.harness": "antigravity", "ork.model": "claude-opus-4-6-thinking" },
    };
    const agyStatus = { sessions: [{ id: "s-agy", harness: "antigravity", account: "/home/u/.agy" }] };
    assert.equal(activeUsage(claudeOnAgy, agyNamedOnly, agyStatus, nowMs).label, "Unavailable");

    // When an account has named pools and none counts for the model, its credits still show on the badge.
    const codexSparkWithCredits = {
      accounts: [
        {
          harness: "codex",
          account: "/home/u/.codex",
          name: "Codex",
          read: nowSec - 20,
          pools: [{ name: "GPT-5.3-Codex-Spark", windows: [{ name: "5h", minutes: 300, left: 95, resets: nowSec + 3600 }] }],
          credits: { left: 85, currency: null, unlimited: false, resets: null },
        },
      ],
    };
    const codexSolTerm = {
      address: "t-codex",
      labels: { "ork.session": "s-codex", "ork.harness": "codex", "ork.model": "gpt-6-sol" },
    };
    const codexStatus = { sessions: [{ id: "s-codex", harness: "codex", account: "/home/u/.codex" }] };
    const codexBadge = activeUsage(codexSolTerm, codexSparkWithCredits, codexStatus, nowMs);
    assert.equal(codexBadge.label, "85 cr");
    assert.equal(codexBadge.warning, false);

    const codexStrip = [
      mkStrip("/home/u/.codex", "Codex", "Codex · GPT-5.3-Codex-Spark", "GPT-5.3-Codex-Spark", "5h", "1h", 95, nowSec + 3600),
      {
        accountId: "/home/u/.codex",
        provider: "Codex",
        label: "Codex",
        isCredits: true,
        creditsText: "85cr",
        fullCredits: "85 cr",
        fetchedAt: nowMs - 20_000,
      },
    ];
    assert.equal(paneUsage(codexStrip, "codex", "gpt-6-sol", nowMs).label, "85cr");
  });

  it("parses remote ork.quota windows, ignores remote credits, and detects passed resets", () => {
    const remoteTerm = {
      address: "prod/t5",
      machine: "prod",
      labels: {
        "ork.session": "rem-9",
        "ork.harness": "codex",
        "ork.model": "gpt-6-sol",
        "ork.quota": JSON.stringify({
          read: nowSec - 60,
          windows: [
            { name: "5h", minutes: 300, left: 14.9, resets: nowSec + 3600 },
            { name: "7d", minutes: 10_080, left: 55.8, resets: nowSec + 86_400 },
          ],
        }),
      },
    };
    const reading = activeUsage(remoteTerm, multiClaudeQuota, null, nowMs);
    assert.equal(reading.label, "1d 55% · 1h 14% left");
    assert.equal(reading.warning, true);
    assert.equal(
      terminalUsage({ byTerminal: { "prod/t5": reading } }, "prod/t5", remoteTerm, "codex", "gpt-6-sol", nowMs).label,
      "1d 55% · 1h 14% left",
    );

    // Credits never travel on ork.quota; even if present without windows, remoteUsage refuses them.
    const creditOnlyRemote = remoteUsage(
      {
        "ork.harness": "kiro",
        "ork.quota": JSON.stringify({
          read: nowSec - 30,
          windows: [],
          credits: { left: 320, currency: "USD", unlimited: false, resets: null },
        }),
      },
      nowMs,
    );
    assert.equal(creditOnlyRemote.label, "Remote · unavailable");

    const passedRemote = remoteUsage(
      {
        "ork.harness": "codex",
        "ork.quota": JSON.stringify({
          read: nowSec - 120,
          windows: [{ name: "5h", minutes: 300, left: 0, resets: nowSec - 10 }],
        }),
      },
      nowMs,
    );
    assert.equal(passedRemote.label, "5h stale");
    assert.equal(passedRemote.warning, true);

    const fallback = paneUsage(
      [{ provider: "Codex", label: "Codex", fetchedAt: nowMs - 30_000, windowLabel: "5h", countdown: "2h", pct: 77, isRemaining: true }],
      "codex",
      "gpt-6-sol",
      nowMs,
    );
    assert.equal(fallback.label, "2h 77% left");
  });
});
