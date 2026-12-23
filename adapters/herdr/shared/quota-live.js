// Per-terminal, per-pane, and remote `ork.quota` reading helpers.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import {
  canonicalHarness,
  compactModelLabel,
  formatRelativeAge,
  formatResetCountdown,
  harnessLabel,
} from "./identity.js";
import {
  classifyWindowDuration,
  creditLabels,
  quotaWindow,
  windowHasPassedReset,
} from "./quota.js";

export function freshnessMs(provider) {
  return provider === "Agy" ? 660_000 : 300_000;
}

// Exact port of `Pool::counts_for` in `crates/ork-quota/src/reading.rs`:
// a pool without a name counts for every model; a named pool counts when at
// least one alphabetic word of its name (excluding "and" / "or") appears in `model`.
export function poolCountsFor(poolName, model) {
  if (typeof poolName !== "string" || !poolName.trim()) return true;
  const lowerModel = String(model || "").toLowerCase();
  if (!lowerModel) return false;
  return poolName
    .split(/[^\p{L}\p{N}.-]+/u)
    .map((word) => word.replace(/^[.-]+|[.-]+$/gu, ""))
    .filter((word) => /\p{L}/u.test(word))
    .map((word) => word.toLowerCase())
    .filter((word) => word !== "and" && word !== "or")
    .some((word) => lowerModel.includes(word));
}

function unavailableRemote(hint) {
  return { label: "Remote · unavailable", hint, warning: true };
}

function usageLabel(parts, stale) {
  const copy = [...parts];
  const lastValue = copy.findLastIndex((part) => part.endsWith("%"));
  if (lastValue !== -1) copy[lastValue] += " left";
  return (stale ? "Stale · " : "") + (copy.join(" · ") || "Remote");
}

function orderedWindowGroups(windows, preferredKinds) {
  const groups = new Map();
  for (const win of Array.isArray(windows) ? windows : []) {
    if (!win || typeof win !== "object") continue;
    const info = classifyWindowDuration(win);
    const key = info.kind === "other" ? `other:${info.label}` : info.kind;
    if (!groups.has(key)) {
      groups.set(key, { key, label: info.label, minutes: info.minutes ?? Infinity, list: [] });
    }
    groups.get(key).list.push(win);
  }
  const ordered = [];
  for (const kind of preferredKinds) {
    if (groups.has(kind)) {
      ordered.push(groups.get(kind));
      groups.delete(kind);
    }
  }
  const extras = [...groups.values()].sort((a, b) => a.minutes - b.minutes);
  return [...ordered, ...extras];
}

export function remoteUsage(labels = {}, now = Date.now()) {
  const raw = labels["ork.quota"];
  if (!raw) return unavailableRemote("No quota label from this remote session.");
  const invalid = "Invalid remote quota label.";
  if (typeof raw !== "string" || raw.length > 4096) return unavailableRemote(invalid);
  let data;
  try {
    data = JSON.parse(raw);
  } catch {
    return unavailableRemote(invalid);
  }
  if (!data || typeof data !== "object" || Array.isArray(data)) return unavailableRemote(invalid);
  const readSec = data.read;
  if (typeof readSec !== "number" || !Number.isFinite(readSec) || readSec <= 0) {
    return unavailableRemote(invalid);
  }
  const readMs = readSec * 1000;
  if (readMs > now) return unavailableRemote("Remote reading is dated in the future.");
  const expiresAt = readMs + 3_600_000;
  if (now >= expiresAt) {
    return unavailableRemote("Remote reading expired after one hour. Waiting for a new label.");
  }
  const harness = labels["ork.harness"] || "";
  const model = labels["ork.model"] || "";
  const session = labels["ork.session"] || "";
  const staleAt = readMs + freshnessMs(harnessLabel(harness));
  const stale = now >= staleAt;
  let validUntil = expiresAt;
  const parts = [];
  const resets = [];
  const windows = [];
  let hasStaleWindow = false;
  let warning = stale;

  for (const group of orderedWindowGroups(data.windows, ["7d", "5h"])) {
    const period = group.label;
    const matching = group.list;
    if (matching.some((w) => windowHasPassedReset(w.resets, readSec, now))) {
      hasStaleWindow = true;
      warning = true;
      parts.push(`${period} stale`);
      resets.push(`${period} reset pending a new source reading.`);
      continue;
    }
    const valid = matching.filter(
      (w) => typeof w.left === "number" && Number.isFinite(w.left) && w.left >= 0 && w.left <= 100,
    );
    if (valid.length === 0) continue;
    valid.sort((a, b) => a.left - b.left);
    const chosen = valid[0];
    const futureResetMs =
      typeof chosen.resets === "number" && chosen.resets > readSec ? chosen.resets * 1000 : null;
    const pct = Math.floor(chosen.left);
    const unit = (futureResetMs ? formatResetCountdown(futureResetMs, now) : "") || period;
    parts.push(`${unit} ${pct}%`);
    windows.push({ unit, period, pct });
    if (futureResetMs !== null) validUntil = Math.min(validUntil, futureResetMs);
    resets.push(`${period} ${quotaWindow(chosen.left, true, "", futureResetMs, now).reset}`);
    warning ||= chosen.left <= 15;
  }

  if (parts.length === 0 && data.credits && typeof data.credits === "object") {
    const credit = creditLabels(data.credits);
    if (credit.hasCredits) {
      const label = (stale ? "Stale · " : "") + credit.text;
      return {
        remoteSnapshot: {
          raw,
          session,
          harness,
          model,
          validUntil,
          staleAt: stale ? null : staleAt,
        },
        label,
        warning: warning || credit.depleted,
        hint: [
          `Remote · ${model || harnessLabel(harness)}`,
          label,
          `Recorded ${formatRelativeAge(readMs, now)}`,
        ].join("\n"),
      };
    }
  }

  if (parts.length === 0) return unavailableRemote("Remote label has no valid quota windows.");
  const label = usageLabel(parts, stale);
  return {
    remoteSnapshot: { raw, session, harness, model, validUntil, staleAt: stale ? null : staleAt },
    label,
    warning,
    stale: Boolean(stale || hasStaleWindow),
    windows,
    hint: [
      `Remote · ${model || harnessLabel(harness)}`,
      label,
      ...resets,
      `Recorded ${formatRelativeAge(readMs, now)}`,
    ].join("\n"),
  };
}

export function activeUsage(term, quotaData, statusData = null, now = Date.now()) {
  const labels = term?.labels || {};
  if (term?.machine || term?.address?.includes("/")) return remoteUsage(labels, now);
  const sessionId = labels["ork.session"] || "";
  const runId = labels["ork.run"] ? Number(labels["ork.run"]) : null;
  const sessions = Array.isArray(statusData?.sessions) ? statusData.sessions : [];
  const runs = Array.isArray(statusData?.runs) ? statusData.runs : [];
  const session = sessionId ? sessions.find((s) => s?.id === sessionId) : null;
  const runRecord = Number.isFinite(runId) ? runs.find((r) => r?.id === runId) : null;

  const model =
    labels["ork.model"] || session?.model || runRecord?.model || term?.program?.name || "";
  const harness = canonicalHarness(
    labels["ork.harness"] ||
      session?.harness ||
      runRecord?.harness ||
      term?.program?.key ||
      term?.app ||
      "",
  );
  const name = compactModelLabel(model) || harnessLabel(harness);
  const state = (text) => ({ label: text, hint: `${name} · ${text}`, warning: text === "Stale" });

  if (quotaData === undefined) return state("Loading…");
  if (!quotaData || !term || !Array.isArray(quotaData.accounts)) return state("Unavailable");

  const accountKey =
    (typeof session?.account === "string" && session.account) ||
    (typeof runRecord?.account === "string" && runRecord.account) ||
    (typeof session?.home === "string" && session.home) ||
    undefined;

  let candidates = quotaData.accounts.filter((a) => canonicalHarness(a?.harness) === harness);
  if (accountKey !== undefined) {
    candidates = candidates.filter((a) => a.account === accountKey);
  } else if (candidates.length > 1 && session && session.home === null) {
    const usualName = harness === "claude-code" ? "Claude Code" : harnessLabel(harness);
    const usual = candidates.filter((a) => a.name === usualName);
    if (usual.length === 1) candidates = usual;
  }
  if (candidates.length !== 1) return state("Unavailable");

  const [reading] = candidates;
  const readSec =
    typeof reading.read === "number" && Number.isFinite(reading.read) && reading.read > 0
      ? reading.read
      : null;
  if (readSec === null) return state("Unavailable");
  const readMs = readSec * 1000;
  const age = now - readMs;
  if (age < 0) return state("Stale");
  const provider = harnessLabel(harness);
  const isStale = Boolean(reading.problem || quotaData.readFailed || age >= freshnessMs(provider));

  const pools = Array.isArray(reading.pools) ? reading.pools : [];
  const selectedPools = pools.filter((p) => poolCountsFor(p?.name, model));
  const allWindows = selectedPools.flatMap((p) => (Array.isArray(p?.windows) ? p.windows : []));
  if (allWindows.length === 0) {
    const credit = creditLabels(reading.credits);
    if (credit.hasCredits) {
      const label = (isStale ? "Stale · " : "") + credit.text;
      return {
        label,
        warning: isStale || credit.depleted,
        localSnapshot: {
          session: sessionId,
          harness: labels["ork.harness"],
          model: labels["ork.model"],
        },
        hint: [
          name,
          reading.name || reading.account,
          label,
          `Recorded ${formatRelativeAge(readMs, now)}`,
        ]
          .filter(Boolean)
          .join("\n"),
      };
    }
    return state("Unavailable");
  }

  const groups = orderedWindowGroups(allWindows, ["5h", "7d"]);
  const cells = groups.map((group) => {
    const matching = group.list;
    if (matching.some((w) => windowHasPassedReset(w.resets, readSec, now))) {
      return { period: group.label, value: null, status: "Awaiting refresh", reset: "", countdown: "" };
    }
    const valid = matching.filter(
      (w) => typeof w.left === "number" && Number.isFinite(w.left) && w.left >= 0 && w.left <= 100,
    );
    if (valid.length === 0) {
      return { period: group.label, value: null, status: "No data", reset: "", countdown: "" };
    }
    valid.sort((a, b) => a.left - b.left);
    const limit = valid[0];
    const futureResetMs =
      typeof limit.resets === "number" && limit.resets > readSec ? limit.resets * 1000 : null;
    return { period: group.label, ...quotaWindow(limit.left, true, "", futureResetMs, now) };
  });

  if (cells.length === 0 || cells.every((cell) => cell.value == null)) {
    return state(cells.some((cell) => cell.status === "Awaiting refresh") ? "Stale" : "Unavailable");
  }
  const parts = cells
    .map((cell) => {
      if (cell.status === "Awaiting refresh") return `${cell.period} stale`;
      if (cell.value == null) return "";
      return `${cell.countdown || cell.period} ${Math.round(cell.value)}%`;
    })
    .filter(Boolean);
  const label = usageLabel(parts, isStale);
  const hasStaleWindow = cells.some((cell) => cell.status === "Awaiting refresh");
  const isWarning =
    hasStaleWindow || cells.some((cell) => cell.value != null && cell.value <= 15);
  const windows = cells
    .filter((cell) => cell.value != null)
    .map((cell) => ({
      unit: cell.countdown || cell.period,
      period: cell.period,
      pct: Math.round(cell.value),
    }));
  return {
    label,
    warning: isStale || isWarning,
    stale: Boolean(isStale || hasStaleWindow),
    windows,
    localSnapshot: {
      session: sessionId,
      harness: labels["ork.harness"],
      model: labels["ork.model"],
    },
    hint: [
      name,
      reading.name || reading.account,
      label,
      ...cells.map((cell) => cell.reset && `${cell.period} ${cell.reset}`),
      `Recorded ${formatRelativeAge(readMs, now)}`,
    ]
      .filter(Boolean)
      .join("\n"),
  };
}

export function paneUsage(rows, harness, model, now = Date.now()) {
  if (!Array.isArray(rows)) return null;
  const key = canonicalHarness(harness);
  const targetProvider = harnessLabel(key);
  const providerRows = rows.filter((row) =>
    key === "opencode" || key === "openrouter"
      ? row.provider === "OpenCode" || row.provider === "OpenRouter"
      : row.provider === targetProvider,
  );
  if (providerRows.length === 0) return null;

  // Pane identity is not an account selector: bail out when multiple accounts exist.
  const accountIds = new Set(providerRows.map((row) => row.accountId).filter(Boolean));
  if (accountIds.size > 1) return null;
  if (accountIds.size === 0 && providerRows.length > 1) return null;

  const windowMatches = providerRows.filter(
    (row) => !row.isCredits && poolCountsFor(row.poolName || "", model),
  );
  const matches =
    windowMatches.length > 0 ? windowMatches : providerRows.filter((row) => row.isCredits);
  if (matches.length === 0) return null;

  matches.sort((a, b) => {
    const aOrder = a.windowLabel === "7d" ? 0 : 1;
    const bOrder = b.windowLabel === "7d" ? 0 : 1;
    if (aOrder !== bOrder) return aOrder - bOrder;
    const aLeft = a.isRemaining === false && Number.isFinite(a.pct) ? 100 - a.pct : (a.pct ?? Infinity);
    const bLeft = b.isRemaining === false && Number.isFinite(b.pct) ? 100 - b.pct : (b.pct ?? Infinity);
    return aLeft - bLeft;
  });
  const [row] = matches;
  const age = now - row.fetchedAt;
  if (row.stale || !Number.isFinite(row.fetchedAt) || age < 0 || age >= freshnessMs(row.provider)) {
    return null;
  }
  const stamp = new Date(row.fetchedAt).toISOString().slice(11, 16) + " UTC";
  const details = [row.label, "Recorded " + stamp];
  if (row.isCredits) {
    if (!row.creditsText) return null;
    return {
      label: row.creditsText,
      hint: [...details, row.fullCredits || row.creditsText].join(" · "),
    };
  }
  if (
    !["5h", "7d"].includes(row.windowLabel) ||
    !Number.isFinite(row.pct) ||
    row.pct < 0 ||
    row.pct > 100
  ) {
    return null;
  }
  const reset = typeof row.resetAt === "number" ? row.resetAt : Date.parse(row.resetAt);
  if (row.resetAt != null && (!Number.isFinite(reset) || reset <= now || reset > 8.64e15)) {
    return null;
  }
  if (Number.isFinite(reset)) {
    details.push("Resets " + new Date(reset).toISOString().slice(5, 16).replace("T", " ") + " UTC");
  }
  if (row.windowLabel === "7d" && Number.isFinite(row.surplusPts)) {
    details.push((row.surplusPts > 0 ? "+" : "") + row.surplusPts + " vs even pace");
  }
  const left = row.isRemaining === false ? 100 - row.pct : row.pct;
  const pct = Math.round(left);
  const unit = row.countdown || row.windowLabel;
  return {
    label: `${unit} ${pct}% left`,
    hint: details.join(" · "),
    stale: false,
    windows: [{ unit, period: row.windowLabel, pct }],
  };
}

export function terminalUsage(telemetry, address, term, harness, model, now = Date.now()) {
  const reading = telemetry?.byTerminal?.[address];
  if (term?.machine || address?.includes("/")) {
    const snapshot = reading?.remoteSnapshot;
    const labels = term?.labels;
    if (
      snapshot &&
      labels &&
      (snapshot.validUntil == null || now < snapshot.validUntil) &&
      snapshot.raw === labels["ork.quota"] &&
      snapshot.session === (labels["ork.session"] || "") &&
      snapshot.harness === (labels["ork.harness"] || "") &&
      snapshot.model === (labels["ork.model"] || "")
    ) {
      if (snapshot.staleAt != null && now >= snapshot.staleAt) {
        return {
          label: "Stale · " + reading.label,
          warning: true,
          stale: true,
          windows: reading.windows,
          hint: "Waiting for a newer remote reading.",
        };
      }
      return reading;
    }
    if (labels?.["ork.quota"]) return remoteUsage(labels, now);
    if (!snapshot && reading?.label === "Remote · unavailable") return reading;
    return {
      label: "Remote · unavailable",
      hint: "No quota label from this remote session.",
    };
  }
  if (reading?.remoteSnapshot) return null;
  const local = reading?.localSnapshot;
  if (
    local &&
    (!term ||
      local.session !== (term.labels?.["ork.session"] || "") ||
      local.harness !== term.labels?.["ork.harness"] ||
      local.model !== term.labels?.["ork.model"])
  ) {
    return null;
  }
  if (reading || telemetry?.quotaFailed) return reading ?? null;
  return paneUsage(telemetry?.fuelStrip, harness, model, now);
}
