// Sub-agent merging (`ork status` + Herdr `records`), session extraction, and telemetry snapshot.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import {
  canonicalHarness,
  cleanText,
  formatResetCountdown,
  hasAskingQuestion,
  martianColorKey,
  normalizeStatus,
  parseAgentIdentity,
  parseAgentTimestamp,
  repoBasename,
  secToMs,
} from "./identity.js";
import { quotaForHarness } from "./quota.js";

function normalizeRecordTimestampMs(raw) {
  const parsed = parseAgentTimestamp(raw);
  if (parsed === null) return null;
  return parsed < 1e11 ? parsed * 1000 : parsed;
}

function normalizeSubStatus(raw) {
  const text = cleanText(String(raw || ""), 24).toLowerCase();
  if (["blocked", "asking", "error", "waiting", "needs_input"].includes(text)) return "blocked";
  if (["done", "completed", "complete", "finished"].includes(text)) return "done";
  if (["stopped", "interrupted", "cancelled", "canceled"].includes(text)) return "stopped";
  if (["working", "running", "active", "busy"].includes(text)) return "working";
  return text ? "unknown" : "working";
}

function isClaudeSubAgentId(id) {
  return /^a[0-9a-fA-F]{16}$/u.test(id);
}

function parseTerminalRecords(records, parentSessionId = "", knownAgentIds = new Set()) {
  const list = [];
  if (Array.isArray(records)) {
    for (const item of records) {
      if (item && typeof item === "object") {
        list.push([item.id || item.agent_id || item.agentId || item.session || "", item]);
      }
    }
  } else if (records && typeof records === "object") {
    const nested = records.agents || records.subagents;
    if (Array.isArray(nested)) {
      return parseTerminalRecords(nested, parentSessionId, knownAgentIds);
    }
    for (const [key, value] of Object.entries(records)) {
      if (typeof value === "string") list.push([key, { id: key, description: value }]);
      else if (value && typeof value === "object") list.push([key, value]);
    }
  }
  const byId = new Map();
  let anonIdx = 0;
  for (const [rawKey, rec] of list) {
    const rawId = cleanText(
      String(rec.id || rec.agent_id || rec.agentId || rec.session || rawKey || ""),
      128,
    );
    const app = cleanText(String(rec.app || ""), 32).toLowerCase();
    const strippedId = rawId.replace(/^subagent-/u, "");
    if (
      app === "claude-code" &&
      (!strippedId || (!isClaudeSubAgentId(strippedId) && !knownAgentIds.has(strippedId)))
    ) {
      continue;
    }
    const description = cleanText(
      rec.description || rec.task || rec.msg || rec.prompt || rec.summary || rec.title || "",
      160,
    );
    const kind = cleanText(
      rec.kind || rec.agent_type || rec.agentType || rec.subagent_type || rec.type || rec.role || "",
      40,
    );
    if (!rawId && !description && !kind) continue;
    if (parentSessionId && rawId === parentSessionId) continue;
    const normId = (rawId || `record-${++anonIdx}`).replace(/^subagent-/u, "");
    const prev = byId.get(normId);
    const hasState = Boolean(rec.state || rec.status || rec.done === true);
    const status =
      rec.done === true
        ? "done"
        : hasState
          ? normalizeSubStatus(rec.state || rec.status)
          : prev?.status || "working";
    byId.set(normId, {
      id: normId,
      name: cleanText(rec.name || prev?.name || "", 120),
      kind: kind || prev?.kind || "",
      task: description || prev?.task || "",
      model: cleanText(rec.model || prev?.model || "", 60),
      status,
      hasExplicitEnd: status === "done" || status === "stopped",
      since:
        normalizeRecordTimestampMs(
          rec.since ?? rec.at ?? rec.started_at ?? rec.startedAt ?? rec.ts ?? rec.ms,
        ) ??
        prev?.since ??
        null,
    });
  }
  return byId;
}

// Merge `ork status` `session.agents[]` with Herdr's `term.records` (which carries Claude Code descriptions).
export function subAgentsOf(session, term = null) {
  const sessionId = session?.id || session?.session || term?.labels?.["ork.session"] || "";
  const asking = session?.asking && typeof session.asking === "object" ? session.asking : {};
  const rawAgents = Array.isArray(session?.agents)
    ? session.agents
    : Array.isArray(session?.rawAgents)
      ? session.rawAgents
      : [];
  const knownAgentIds = new Set();
  for (const agent of rawAgents) {
    if (!agent || typeof agent !== "object") continue;
    const rawId = cleanText(String(agent.id || agent.session || ""), 128);
    if (rawId) knownAgentIds.add(rawId.replace(/^subagent-/u, ""));
  }
  const recordsById = parseTerminalRecords(term?.records, sessionId, knownAgentIds);
  const merged = [];
  const usedRecordIds = new Set();

  const unmatchedRecords = () =>
    [...recordsById.values()].filter((r) => !usedRecordIds.has(r.id) && !r.hasExplicitEnd);

  for (const agent of rawAgents) {
    if (!agent || typeof agent !== "object") continue;
    const rawId = cleanText(String(agent.id || agent.session || ""), 128);
    if (!rawId) continue;
    const normId = rawId.replace(/^subagent-/u, "");
    let rec = recordsById.get(normId) || null;
    if (!rec && rawAgents.length === 1) {
      const candidates = unmatchedRecords();
      if (candidates.length === 1) rec = candidates[0];
    }
    if (rec) usedRecordIds.add(rec.id);
    const isAsking = Object.hasOwn(asking, rawId) || Object.hasOwn(asking, normId);
    const sinceMs =
      (isAsking ? secToMs(asking[rawId] ?? asking[normId]) : null) ??
      secToMs(agent.since) ??
      parseAgentTimestamp(agent.startedAt) ??
      rec?.since ??
      null;
    const kind = cleanText(agent.kind || rec?.kind || "", 40);
    const task = cleanText(rec?.task || agent.task || "", 160);
    merged.push({
      id: normId,
      session: rawId,
      name: cleanText(rec?.name || agent.name || "", 120),
      kind,
      task,
      description: task,
      model: cleanText(rec?.model || agent.model || "", 60),
      status: isAsking ? "blocked" : "working",
      since: sinceMs,
      startedAt: sinceMs,
    });
  }

  for (const rec of recordsById.values()) {
    if (usedRecordIds.has(rec.id)) continue;
    if (rec.hasExplicitEnd && session) continue;
    const isAsking = Object.hasOwn(asking, rec.id);
    merged.push({
      id: rec.id,
      session: rec.id,
      name: rec.name,
      kind: rec.kind,
      task: rec.task,
      description: rec.task,
      model: rec.model,
      status: isAsking ? "blocked" : rec.status,
      since: rec.since,
      startedAt: rec.since,
    });
  }

  return merged.slice(0, 12);
}

export function extractSessionsFromStatus(statusData) {
  if (!statusData || typeof statusData !== "object") return [];
  const entries = [];
  const seen = new Set();

  const sessions = Array.isArray(statusData.sessions) ? statusData.sessions : [];
  for (const s of sessions) {
    if (!s || typeof s !== "object") continue;
    const id = cleanText(s.id || "", 128);
    const name = cleanText(s.name || id, 120);
    const key = id || name;
    if (!key || seen.has(`s:${key}`)) continue;
    seen.add(`s:${key}`);
    const isAsking = hasAskingQuestion(s.asking);
    const askingTimes = isAsking
      ? Object.values(s.asking).filter((v) => typeof v === "number" && Number.isFinite(v))
      : [];
    const sinceSec = askingTimes.length > 0 ? Math.min(...askingTimes) : s.since;
    const status = normalizeStatus(s.state, s.asking);
    const cwd = cleanText(s.directory || s.worktree || s.project || "", 200);
    const repoName = cleanText(repoBasename(s.project || s.worktree || cwd), 48);
    entries.push({
      kind: "session",
      session: id,
      process: s.process,
      name,
      harness: cleanText(s.harness || "", 32),
      account: cleanText(s.account || s.home || "", 200),
      home: s.home ?? null,
      model: cleanText(s.model || "", 60),
      effort: cleanText(s.effort || "", 20),
      chosenEffort: cleanText(s.chosen_effort || "", 20),
      status,
      state: status === "working" ? "busy" : "idle",
      focus: cleanText(s.focus || "", 240) || repoName,
      rawFocus: cleanText(s.focus || "", 240),
      branch: cleanText(s.branch || "", 100),
      cwd,
      worktree: cleanText(s.worktree || "", 200),
      project: cleanText(s.project || "", 200),
      since: secToMs(sinceSec),
      startedAt: secToMs(s.started),
      rawAgents: Array.isArray(s.agents) ? s.agents : [],
      asking: s.asking && typeof s.asking === "object" ? s.asking : {},
    });
  }

  const runs = Array.isArray(statusData.runs) ? statusData.runs : [];
  for (const r of runs) {
    if (!r || typeof r !== "object" || typeof r.id !== "number") continue;
    const key = `run:${r.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const runKind = r.kind === "consult" ? "consult" : "run";
    const what = runKind === "consult" ? "a question" : "a task";
    const caller = cleanText(r.caller || "", 120);
    const focus = r.failure
      ? cleanText(r.failure, 240)
      : `${what}${caller ? ` from ${caller}` : ""}`;
    let status = "working";
    if (r.failure) status = "blocked";
    else if (r.seconds != null) status = "done";
    entries.push({
      kind: "run",
      runId: r.id,
      runKind,
      caller,
      session: "",
      name: `run ${r.id}`,
      harness: cleanText(r.harness || "", 32),
      account: cleanText(r.account || "", 200),
      model: cleanText(r.model || "", 60),
      effort: cleanText(r.effort || "", 20),
      status,
      state: status === "working" ? "busy" : "idle",
      focus,
      rawFocus: focus,
      branch: "",
      cwd: cleanText(r.directory || "", 200),
      since: secToMs(r.started),
      startedAt: secToMs(r.started),
      rawAgents: [],
      asking: {},
    });
  }

  return entries;
}

export function buildTelemetrySnapshot(statusData, quotaAccounts = [], terminalsList = [], statusFailed = false) {
  const agentsBySession = {};
  const agentsByShort = {};
  const peers = extractSessionsFromStatus(statusData);
  for (const peer of peers) {
    const identity = parseAgentIdentity(peer.name, peer.model, peer.effort);
    const record = {
      session: peer.session,
      process: statusFailed ? undefined : peer.process,
      runId: peer.runId ?? null,
      fullName: peer.name,
      task: peer.rawFocus,
      shortName: identity.shortName,
      harness: peer.harness,
      model: peer.model,
      modelShort: identity.modelShort,
      effort: peer.effort,
      chosenEffort: peer.chosenEffort || "",
      effortLabel: identity.effortLabel,
      effortLevel: identity.effortLevel,
      colorKey: martianColorKey(peer.name),
    };
    if (peer.session) agentsBySession[peer.session] = record;
    if (identity.shortName) agentsByShort[identity.shortName] = record;
  }

  const helpersByTerminal = {};
  const sessionById = new Map(
    (Array.isArray(statusData?.sessions) ? statusData.sessions : [])
      .filter((s) => s?.id)
      .map((s) => [s.id, s]),
  );
  for (const term of Array.isArray(terminalsList) ? terminalsList : []) {
    const address = cleanText(term?.address || "", 128);
    if (!address) continue;
    const sid = cleanText(term?.labels?.["ork.session"] || "", 128);
    const helpers = subAgentsOf(sid ? sessionById.get(sid) : null, term);
    if (helpers.length > 0) helpersByTerminal[address] = { session: sid, helpers };
  }

  const quotaByHarness = {};
  for (const key of [
    "claude",
    "claude-code",
    "codex",
    "agy",
    "agy:claude",
    "antigravity",
    "gemini",
    "opencode",
    "kiro",
  ]) {
    const q = quotaForHarness(key, quotaAccounts);
    if (q) quotaByHarness[key] = q;
  }

  const activeHarnesses = new Set(peers.map((p) => canonicalHarness(p.harness)));
  const list = Array.isArray(quotaAccounts) ? quotaAccounts : [];
  const pctPools = list.filter((acc) => !acc.isCredits);
  const priorityCredits = list.filter(
    (acc) =>
      acc.isCredits &&
      (activeHarnesses.has(acc.harness) ||
        (acc.isApiWallet && (!activeHarnesses.has("kiro") || activeHarnesses.has("opencode")))),
  );
  const secondaryCredits = list.filter(
    (acc) => acc.isCredits && !priorityCredits.includes(acc),
  );

  const fuelStrip = [];
  for (const acc of [...pctPools, ...priorityCredits, ...secondaryCredits]) {
    if (acc.unavailable) continue;
    if (acc.isCredits) {
      fuelStrip.push({
        id: acc.id,
        accountId: acc.accountId,
        short: acc.shortCode || "OR",
        label: acc.label,
        isCredits: true,
        provider: acc.provider,
        fetchedAt: acc.fetchedAt,
        creditsText: acc.creditsCompact || acc.creditsText,
        fullCredits: acc.creditsText,
        stale: acc.stale,
      });
      continue;
    }
    const other = acc.otherWindows?.[0];
    const pct = acc.weekly ?? acc.fiveHour ?? other?.percent;
    if (pct == null) continue;
    let windowLabel = other?.windowLabel;
    if (acc.weekly != null) windowLabel = "7d";
    else if (acc.fiveHour != null) windowLabel = "5h";
    const resetAt = acc.weekly == null ? acc.fiveResetAt : acc.weekResetAt;
    fuelStrip.push({
      id: acc.id,
      accountId: acc.accountId,
      short: acc.shortCode || acc.label.slice(0, 2).toUpperCase(),
      label: acc.label,
      pct,
      stale: acc.stale,
      windowLabel,
      provider: acc.provider,
      pool: acc.pool,
      poolName: acc.poolName || "",
      fetchedAt: acc.fetchedAt,
      countdown: formatResetCountdown(resetAt),
      resetAt,
      isRemaining: acc.isRemaining,
      fiveHour: acc.fiveHour,
      pacePct: acc.pacePct ?? null,
      surplusPts: acc.surplusPts ?? null,
      reset: acc.weekReset || acc.fiveReset || other?.reset || "",
      expiring: Boolean(acc.expiringSoon),
      isCredits: false,
    });
  }

  const count = statusData?.gate?.queue?.length;
  const gateWait = !statusFailed && count ? { count, asOf: statusData.now } : null;
  return { agentsBySession, agentsByShort, helpersByTerminal, quotaByHarness, fuelStrip, gateWait };
}
