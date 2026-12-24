// Pure quota, credit balance, and window summary helpers for `ork quota --json`.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import {
  canonicalHarness,
  cleanText,
  formatRelativeAge,
  formatResetCountdown,
  harnessLabel,
  secToMs,
} from "./identity.js";
export {
  API_WALLETS,
  balanceEditor,
  latestBalance,
  newestAccountReadMs,
  parseBalanceReading,
  walletBalance,
} from "./wallets.js";

export function clampPercent(value) {
  if (typeof value !== "number" || !Number.isFinite(value)) return null;
  return Math.max(0, Math.min(100, Math.round(value)));
}

// Written out because the engine of Herdr has no Intl: `toLocaleString` neither rounds nor groups there.
function formatDecimal(amount, minDecimals, maxDecimals) {
  const [whole, fraction = ""] = Math.abs(amount).toFixed(maxDecimals).split(".");
  const decimals = fraction.replace(/0+$/u, "").padEnd(minDecimals, "0");
  const grouped = whole.replaceAll(/\B(?=(?:\d{3})+$)/gu, ",");
  return (amount < 0 ? "-" : "") + grouped + (decimals && `.${decimals}`);
}

export function creditLabels(credits) {
  if (!credits || typeof credits !== "object") {
    return { text: "", compact: "", hasCredits: false, depleted: false };
  }
  if (credits.unlimited === true) {
    return { text: "Unlimited", compact: "Unlimited", hasCredits: true, depleted: false };
  }
  const value =
    typeof credits.left === "number" && Number.isFinite(credits.left) ? credits.left : null;
  if (value === null) return { text: "", compact: "", hasCredits: false, depleted: false };
  const rawCurrency =
    typeof credits.currency === "string" ? credits.currency.trim().toUpperCase() : "";
  const currency = /^[A-Z]{3}$/u.test(rawCurrency) ? rawCurrency : "";
  const depleted = value <= 0;
  if (currency) {
    if (value > 0 && value < 0.01) {
      const subCent = `${currency} <0.01`;
      return { text: subCent, compact: subCent, hasCredits: true, depleted: false };
    }
    const text = `${currency} ${formatDecimal(value, 2, 2)}`;
    const compact =
      value >= 1000 ? `${currency} ${(value / 1000).toFixed(1).replace(/\.0$/u, "")}k` : text;
    return { text, compact, hasCredits: true, depleted };
  }
  const display = Number.isInteger(value) ? formatDecimal(value, 0, 0) : formatDecimal(value, 0, 2);
  const text = `${display} cr`;
  let compact = `${value.toFixed(1)}cr`;
  if (value >= 1000) compact = `${(value / 1000).toFixed(1).replace(/\.0$/u, "")}k`;
  else if (value >= 10) compact = `${Math.round(value)}cr`;
  return { text, compact, hasCredits: true, depleted };
}

// A window whose `resets` has passed since `read` waits for new numbers and does not count as used up.
export function windowHasPassedReset(resetsSec, readSec, nowMs = Date.now()) {
  if (typeof resetsSec !== "number" || !Number.isFinite(resetsSec) || resetsSec <= 0) return false;
  const resetsMs = resetsSec * 1000;
  if (typeof readSec === "number" && Number.isFinite(readSec) && readSec > 0) {
    return resetsSec > readSec && resetsMs <= nowMs;
  }
  return resetsMs <= nowMs;
}

function shortPoolCode(harness, baseLabel, poolName) {
  let base = cleanText(baseLabel.slice(0, 2), 6).toUpperCase() || "QU";
  if (harness === "claude-code") base = "CL";
  else if (harness === "codex") base = "CO";
  else if (harness === "antigravity") base = "AG";
  else if (harness === "kiro") base = "KI";
  else if (harness === "opencode" || harness === "openrouter") base = "OR";
  const pool = cleanText(poolName || "", 24);
  return pool ? `${base}·${pool[0].toUpperCase()}` : base;
}

export function classifyWindowDuration(win) {
  const mins = typeof win?.minutes === "number" && win.minutes > 0 ? win.minutes : null;
  const name = cleanText(win?.name || "", 24).toLowerCase();
  if (mins === 300 || name === "5h") return { kind: "5h", minutes: 300, label: "5h" };
  if (mins === 10_080 || name === "weekly" || name === "7d" || name === "wk") {
    return { kind: "7d", minutes: 10_080, label: "7d" };
  }
  return { kind: "other", minutes: mins, label: cleanText(win?.name || "Other", 16) || "Other" };
}

function blankPoolRow(fields) {
  return {
    unavailable: false,
    fiveHour: null,
    weekly: null,
    fiveReset: "",
    weekReset: "",
    fiveResetAt: null,
    weekResetAt: null,
    otherWindows: [],
    pacePct: null,
    surplusPts: null,
    bankedResets: null,
    expiringSoon: false,
    active: false,
    isRemaining: true,
    isCredits: false,
    creditsText: "",
    creditsCompact: "",
    ...fields,
  };
}

function formatCreditPart(part, currency, accountUnlimited, nowMs) {
  if (!part || typeof part !== "object") return "";
  const name = cleanText(part.name || "Credits", 60) || "Credits";
  let amountText = "";
  if (part.unlimited === true || (part.left == null && accountUnlimited)) {
    amountText = "unlimited";
  } else if (typeof part.left === "number" && Number.isFinite(part.left)) {
    const credit = creditLabels({ left: part.left, currency });
    if (!credit.text) return "";
    amountText = `${credit.text} left`;
  } else {
    return "";
  }
  const expiresMs = secToMs(part.expires);
  let expiry = "";
  if (expiresMs !== null) {
    expiry =
      expiresMs > nowMs ? ` · expires in ${formatResetCountdown(expiresMs, nowMs)}` : " · expired";
  }
  return cleanText(`${name}: ${amountText}${expiry}`, 140);
}

export function normalizeQuotaAccounts(payload, nowMs = Date.now()) {
  const accounts = Array.isArray(payload?.accounts) ? payload.accounts : [];
  const rows = [];

  for (const acc of accounts) {
    if (!acc || typeof acc !== "object") continue;
    const harness = canonicalHarness(acc.harness);
    const accountKey = cleanText(acc.account || acc.name || harness || "account", 200);
    const baseLabel = cleanText(acc.name || acc.account || harness || "Account", 48);
    const readSec =
      typeof acc.read === "number" && Number.isFinite(acc.read) && acc.read > 0 ? acc.read : null;
    const fetchedAt = readSec !== null ? readSec * 1000 : NaN;
    const problem = cleanText(acc.problem || "", 160);
    const bankedResets =
      typeof acc.banked_resets === "number" &&
      Number.isFinite(acc.banked_resets) &&
      acc.banked_resets >= 0
        ? Math.trunc(acc.banked_resets)
        : null;
    const pools = Array.isArray(acc.pools) ? acc.pools : [];
    const ageText = Number.isFinite(fetchedAt) ? formatRelativeAge(fetchedAt, nowMs) : "";
    const problemStale =
      problem && Number.isFinite(fetchedAt) ? (ageText ? `Stale · ${ageText}` : "Stale") : "";
    let emittedForAccount = 0;

    for (const pool of pools) {
      const windows = Array.isArray(pool?.windows) ? pool.windows : [];
      if (windows.length === 0) continue;
      const poolName = cleanText(pool?.name || "", 40);
      const poolId = poolName ? poolName.toLowerCase() : "all";
      const showPool = poolName && !baseLabel.toLowerCase().includes(poolName.toLowerCase());
      const row = blankPoolRow({
        id: `${accountKey}:${poolId}`,
        accountId: accountKey,
        harness,
        pool: poolId,
        poolName,
        shortCode: shortPoolCode(harness, baseLabel, poolName),
        label: cleanText(showPool ? `${baseLabel} · ${poolName}` : baseLabel, 56),
        provider: harnessLabel(harness),
        fetchedAt,
        problem,
        stale: problemStale,
        bankedResets,
      });

      for (const win of windows) {
        if (!win || typeof win !== "object") continue;
        const info = classifyWindowDuration(win);
        if (windowHasPassedReset(win.resets, readSec, nowMs)) {
          row.stale ||= "Reset awaiting refresh";
          if (info.kind === "5h") row.fiveResetAt = win.resets * 1000;
          else if (info.kind === "7d") row.weekResetAt = win.resets * 1000;
          continue;
        }
        const pct = clampPercent(win.left);
        if (pct === null) continue;
        const futureResetSec =
          typeof win.resets === "number" &&
          Number.isFinite(win.resets) &&
          win.resets > 0 &&
          (readSec === null || win.resets > readSec)
            ? win.resets
            : null;
        const resetAt = futureResetSec !== null ? futureResetSec * 1000 : null;
        const reset = resetAt !== null ? formatResetCountdown(resetAt, nowMs) : "";

        if (info.kind === "5h") {
          row.fiveHour = pct;
          row.fiveReset = reset;
          row.fiveResetAt = resetAt;
        } else if (info.kind === "7d") {
          row.weekly = pct;
          row.weekReset = reset;
          row.weekResetAt = resetAt;
          if (resetAt !== null && resetAt > nowMs) {
            row.pacePct = clampPercent(((resetAt - nowMs) / (7 * 86_400_000)) * 100);
          }
          if (typeof win.pace === "number" && Number.isFinite(win.pace)) {
            row.surplusPts = Math.round(win.pace);
            if (
              pct > 0 &&
              win.pace >= 15 &&
              resetAt !== null &&
              (resetAt - nowMs) * 5 < 7 * 86_400_000
            ) {
              row.expiringSoon = true;
            }
          } else if (row.pacePct !== null) {
            row.surplusPts = pct - row.pacePct;
          }
        } else {
          row.otherWindows.push({ windowLabel: info.label, percent: pct, reset, resetAt });
        }
      }

      if (
        row.stale === "Reset awaiting refresh" &&
        row.fiveHour === null &&
        row.weekly === null &&
        row.otherWindows.length === 0
      ) {
        row.unavailable = true;
      }
      rows.push(row);
      emittedForAccount += 1;
    }

    if (acc.credits && typeof acc.credits === "object") {
      const credit = creditLabels(acc.credits);
      const isCurrencyWallet =
        Boolean(acc.credits.currency) ||
        harness === "opencode" ||
        baseLabel.toLowerCase() === "openrouter";
      const shouldInclude =
        credit.hasCredits &&
        (isCurrencyWallet ||
          pools.length === 0 ||
          acc.credits.unlimited === true ||
          (typeof acc.credits.left === "number" && acc.credits.left > 0) ||
          acc.credits.resets != null);
      if (shouldInclude) {
        const details = [];
        const resetMs = secToMs(acc.credits.resets);
        if (resetMs !== null) {
          details.push(`Plan resets ${new Date(resetMs).toISOString().slice(0, 10)}`);
        }
        for (const part of Array.isArray(acc.credits.parts) ? acc.credits.parts : []) {
          const line = formatCreditPart(
            part,
            acc.credits.currency,
            acc.credits.unlimited === true,
            nowMs,
          );
          if (line) details.push(line);
        }
        rows.push(
          blankPoolRow({
            id: `${accountKey}:credits`,
            accountId: accountKey,
            harness,
            pool: "credits",
            shortCode: shortPoolCode(isCurrencyWallet ? "openrouter" : harness, baseLabel, ""),
            label: baseLabel,
            provider: harnessLabel(harness),
            fetchedAt,
            problem,
            stale: problemStale,
            bankedResets,
            unavailable: !credit.text,
            details,
            depleted: credit.depleted,
            isApiWallet: isCurrencyWallet,
            isCredits: Boolean(credit.text),
            creditsText: credit.text,
            creditsCompact: credit.compact,
          }),
        );
        emittedForAccount += 1;
      }
    }

    if (emittedForAccount === 0 && problem) {
      rows.push(
        blankPoolRow({
          id: `${accountKey}:unavailable`,
          accountId: accountKey,
          harness,
          pool: "all",
          shortCode: shortPoolCode(harness, baseLabel, ""),
          label: baseLabel,
          provider: harnessLabel(harness),
          fetchedAt,
          problem,
          stale: problemStale,
          bankedResets,
          unavailable: true,
        }),
      );
    }
  }
  return rows;
}

export function normalizeApiUsage(payload) {
  const accounts = Array.isArray(payload?.accounts) ? payload.accounts : [];
  const usage = [];
  for (const acc of accounts) {
    const credits = acc?.credits;
    const rawCurrency =
      typeof credits?.currency === "string" ? credits.currency.trim().toUpperCase() : "";
    if (!/^[A-Z]{3}$/u.test(rawCurrency)) continue;
    const accountKey = cleanText(acc.account || acc.name || acc.harness || "account", 200);
    const label = cleanText(acc.name || acc.account || acc.harness || "Account", 56);
    const provider = harnessLabel(acc.harness);
    const stale = acc.problem ? "Stale" : "";
    const fetchedAt = secToMs(acc.read) ?? NaN;
    if (typeof credits.spent === "number" && Number.isFinite(credits.spent)) {
      usage.push({
        id: `${accountKey}:spent`,
        label,
        provider,
        amount: `${rawCurrency} ${formatDecimal(credits.spent, 2, 2)}`,
        stale,
        period: "All time",
        source: "Provider API",
        fetchedAt,
      });
    }
    if (typeof credits.spent_month === "number" && Number.isFinite(credits.spent_month)) {
      usage.push({
        id: `${accountKey}:spent-month`,
        label,
        provider,
        amount: `${rawCurrency} ${formatDecimal(credits.spent_month, 2, 2)}`,
        stale,
        period: "Month to date",
        source: "Provider API",
        fetchedAt,
      });
    }
  }
  return usage;
}

export function quotaWindow(percent, remaining, reset, resetAt, now = Date.now()) {
  const at = typeof resetAt === "number" ? resetAt : Date.parse(resetAt);
  if (Number.isFinite(at) && at <= now) {
    return { value: null, status: "Awaiting refresh", reset: "", countdown: "" };
  }
  const countdown = (Number.isFinite(at) ? formatResetCountdown(at, now) : "") || reset || "";
  const amount = clampPercent(percent);
  const resetLabel = countdown ? "Resets in " + countdown : "";
  if (amount == null) return { value: null, status: "No data", reset: resetLabel, countdown };
  const value = remaining === false ? 100 - amount : amount;
  let status = "";
  if (value === 0) status = "Out";
  else if (value <= 15) status = "Low";
  return { value, status, reset: resetLabel || "Reset unknown", countdown };
}

export function quotaForHarness(rawHarness, quotaAccounts = []) {
  const raw = cleanText(String(rawHarness || ""), 32).toLowerCase();
  const list = Array.isArray(quotaAccounts) ? quotaAccounts : [];
  if (!raw || list.length === 0) return null;

  let match = null;
  if (raw === "claude" || raw === "claude-code") {
    match =
      list.find((acc) => !acc.isCredits && acc.provider === "Claude" && acc.pool === "all") ||
      list.find((acc) => !acc.isCredits && acc.provider === "Claude");
  } else if (raw === "codex") {
    match = list.find((acc) => !acc.isCredits && acc.provider === "Codex");
  } else if (raw === "agy:claude" || raw === "antigravity:claude-gpt") {
    match =
      list.find((acc) => acc.provider === "Agy" && /claude|gpt/iu.test(acc.poolName || acc.pool)) ||
      list.find((acc) => acc.provider === "Agy");
  } else if (["agy", "antigravity", "gemini"].includes(raw)) {
    match =
      list.find((acc) => acc.provider === "Agy" && /gemini/iu.test(acc.poolName || acc.pool)) ||
      list.find((acc) => acc.provider === "Agy");
  } else if (raw === "opencode" || raw === "openrouter") {
    match = list.find((acc) => acc.isCredits && (acc.harness === "opencode" || acc.isApiWallet));
  } else if (raw === "kiro" || raw === "kiro-cli") {
    match = list.find((acc) => acc.isCredits && acc.harness === "kiro");
  }

  if (!match || match.stale) return null;
  if (match.isCredits) {
    return {
      short: match.shortCode || "OR",
      label: match.label,
      pct: null,
      isCredits: true,
      creditsText: match.creditsText,
      creditsCompact: match.creditsCompact || match.creditsText,
    };
  }
  const pct = match.weekly ?? match.fiveHour;
  if (pct == null) return null;
  return {
    short: match.shortCode || "",
    label: match.label,
    pct,
    fiveHour: match.fiveHour,
    weekly: match.weekly,
    pacePct: match.pacePct ?? null,
    surplusPts: match.surplusPts ?? null,
    reset: match.weekReset || match.fiveReset || "",
    fiveReset: match.fiveReset || "",
    expiring: Boolean(match.expiringSoon),
    isRemaining: match.isRemaining !== false,
    isCredits: false,
  };
}

export function usageSummary(
  {
    quotaAccounts = [],
    quotaFailed = false,
    quotaUpdatedAt = "",
    quotaFetchedAtMs = 0,
    isFetchingQuota = false,
    apiUsage = [],
  } = {},
  now = Date.now(),
) {
  if (quotaFailed) return { label: "Refresh failed", warning: true };
  if (isFetchingQuota) return { label: "Updating…" };
  if (!quotaUpdatedAt) return { label: "Quotas & balances" };
  if (quotaFetchedAtMs && now - quotaFetchedAtMs >= 300_000) {
    return {
      label: "Cached · " + formatRelativeAge(quotaFetchedAtMs, now) + " ago",
      warning: true,
    };
  }
  let lowest;
  let isMissing = false;
  for (const row of quotaAccounts) {
    if (row.stale === "Reset awaiting refresh") return { label: "Reset pending", warning: true };
    if (row.stale) return { label: "Stale readings", warning: true };
    if (row.unavailable) isMissing = true;
    if (row.isCredits) continue;
    const windows = [
      ["5h", row.fiveHour, row.fiveResetAt],
      ["7d", row.weekly, row.weekResetAt],
      ...(row.otherWindows || []).map((item) => [item.windowLabel, item.percent, item.resetAt]),
    ];
    for (const [period, percent, resetAt] of windows) {
      if (percent == null && resetAt == null) continue;
      const cell = quotaWindow(percent, row.isRemaining, "", resetAt, now);
      if (cell.value == null) return { label: "Reset pending", warning: true };
      if (!lowest || cell.value < lowest.value) lowest = { ...cell, period, account: row.label };
    }
  }
  if (lowest?.status) {
    return {
      label: `${lowest.status} · ${lowest.period} ${lowest.value}%`,
      detail: lowest.account,
      warning: true,
    };
  }
  if (isMissing || apiUsage.some((row) => row.amount === "Unavailable" || row.stale)) {
    return { label: "Missing readings", warning: true };
  }
  if (lowest) {
    return { label: `Min ${lowest.period} · ${lowest.value}% left`, detail: lowest.account };
  }
  if (quotaAccounts.length > 0) return { label: "Balances & spend" };
  return { label: "No quota data", warning: true };
}
