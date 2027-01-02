// Pure view-model helpers for the `ork` Herdr Desktop GPUI mods.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import {
  agentLifetimeSince,
  botIconForStatus,
  cleanTerminalTaskTitle,
  cleanText,
  harnessIconSpec,
  harnessLabel,
  martianColorKey,
  normalizeStatus,
  parseAgentIdentity,
  shortMartianName,
  shownEffort,
} from "./identity.js";
import {
  attentionInbox,
  detectNotificationTransitions,
  formatTerminalRows,
  groupInbox,
  monitorRows,
  nextPollDelayMs,
  summarizeCounts,
} from "./inbox.js";
import { quotaForHarness } from "./quota.js";
import { buildTelemetrySnapshot, extractSessionsFromStatus, subAgentsOf } from "./subagents.js";
import { isWaiting, labelState, workerUpdate } from "./worker.js";

export {
  attentionInbox,
  buildTelemetrySnapshot,
  detectNotificationTransitions,
  extractSessionsFromStatus,
  formatTerminalRows,
  groupInbox,
  monitorRows,
  nextPollDelayMs,
  subAgentsOf,
  summarizeCounts,
};

export function activeTerminal(focus) {
  return focus?.shown || focus?.terminal || (!focus?.pane && focus?.agent) || "";
}

export function destination(command) {
  return ["quota", "usage"].includes(command) ? "usage" : "agents";
}

export function agentReport(term, status, since) {
  const report = term?.report;
  if (!report?.state || normalizeStatus(report.state) !== status) return {};
  if (term.status && normalizeStatus(term.status) !== status) return {};
  if (Number.isFinite(since) && Number.isFinite(term.status_ms) && term.status_ms < since) {
    return {};
  }
  const message = cleanText(report.msg, 320);
  if (status === "blocked") {
    const kind = {
      permission: "Permission needed",
      question: "Question",
      auth: "Sign-in required",
    }[report.kind];
    const reason = report.state === "error" ? "Error" : kind;
    return { attention: [reason, message].filter(Boolean).join(" · ") };
  }
  if (status === "working" || status === "done") return { activity: message };
  return {};
}

export function agentDetails(row) {
  const effort =
    row?.effortLabel === "none" ? "No effort" : row?.effortLabel && `${row.effortLabel} effort`;
  const subCount =
    Number(row?.subAgentCount) || (Array.isArray(row?.subAgents) ? row.subAgents.length : 0);
  const subs = subCount === 1 ? "1 sub-agent" : subCount > 1 ? `${subCount} sub-agents` : "";
  return [effort, subs].filter(Boolean);
}

// Resume starts a live child with `ork.session=<id>` right away over the exited shell host.
function restoredChildren(terminals, byAddress, live) {
  const children = new Map();
  for (const term of terminals) {
    const session = term.labels?.["ork.session"];
    if (!session || term.state !== "live" || !term.parent || term.parent === term.address) continue;
    const host = byAddress.get(term.parent);
    if (
      !host?.program?.shell ||
      host.program.agent ||
      host.status ||
      live.has(host.address) ||
      host.labels?.["ork.session"] !== session
    ) {
      continue;
    }
    if (children.has(host.address)) {
      children.set(host.address, null);
      continue;
    }
    children.set(host.address, {
      ...term,
      parent: host.parent,
      labels: {
        "ork.session": session,
        "ork.name": host.labels["ork.name"],
        "ork.harness": host.labels["ork.harness"],
        "ork.model": host.labels["ork.model"],
        "ork.effort": host.labels["ork.effort"],
        ...term.labels,
      },
    });
  }
  return children;
}

function isWithinFolder(candidateCwd, folder) {
  const child = cleanText(candidateCwd, 300).replace(/\/+$/u, "");
  const root = cleanText(folder, 300).replace(/\/+$/u, "");
  return Boolean(child && root && (child === root || child.startsWith(`${root}/`)));
}

export function buildTerminalRows({
  spaceId = "",
  spaceFolder = "",
  spaceTabIds = [],
  terminals = [],
  panes = [],
  quotaAccounts = [],
} = {}) {
  const terminalList = Array.isArray(terminals) ? terminals : [];
  const paneList = Array.isArray(panes) ? panes : [];
  const tabIdSet = new Set(Array.isArray(spaceTabIds) ? spaceTabIds.filter(Boolean) : []);
  const paneByTerminal = new Map();
  const inScopeTerminals = new Set();
  for (const pane of paneList) {
    if (!pane?.terminal) continue;
    paneByTerminal.set(pane.terminal, pane);
    if (tabIdSet.has(pane.tab)) inScopeTerminals.add(pane.terminal);
  }
  const scopeFolder = cleanText(spaceFolder || "", 300);

  const candidates = [];
  const seenSessions = new Set();
  for (const term of terminalList) {
    const addr = cleanText(term?.address || term?.id || "", 128);
    if (!addr) continue;
    const labels = term?.labels && typeof term.labels === "object" ? term.labels : {};
    const hasOrkLabel = ["ork.name", "ork.session", "ork.run", "ork.task"].some((it) => labels[it]);
    const isAgentProgram = Boolean(term?.program?.agent || term?.status);
    if (!hasOrkLabel && !isAgentProgram) continue;
    const machine = term?.machine || (addr.includes("/") ? addr.split("/", 1)[0] : "");
    const session = cleanText(labels["ork.session"] || "", 128);
    const sessionScopeKey = session ? `${machine}\0${session}` : "";
    if (sessionScopeKey && seenSessions.has(sessionScopeKey)) continue;
    if (sessionScopeKey) seenSessions.add(sessionScopeKey);
    const pane = paneByTerminal.get(addr) || null;
    const effectiveCwd = cleanText(pane?.cwd || term?.cwd || "", 200);
    const effectiveBranch = cleanText(pane?.branch || term?.branch || "", 80);
    const isMatchingSpace = Boolean(
      inScopeTerminals.has(addr) ||
      (term?.parent && inScopeTerminals.has(term.parent)) ||
      (spaceId && labels["herdr.space"] === spaceId) ||
      (scopeFolder && isWithinFolder(effectiveCwd, scopeFolder)),
    );
    if (isMatchingSpace) inScopeTerminals.add(addr);
    candidates.push({ term, addr, labels, session, effectiveCwd, effectiveBranch, isMatchingSpace });
  }

  const hasScopeFilter = Boolean(scopeFolder || spaceId || tabIdSet.size > 0);
  const scoped = hasScopeFilter
    ? candidates.filter(
        (item) =>
          item.isMatchingSpace ||
          Boolean(item.term?.parent && inScopeTerminals.has(item.term.parent)),
      )
    : candidates;

  return scoped.map(({ term, addr, labels, session, effectiveCwd, effectiveBranch }) => {
    const rawRun = cleanText(labels["ork.run"] || "", 32);
    const runId = /^\d+$/u.test(rawRun) ? Number(rawRun) : null;
    const fallbackName = runId !== null ? `run ${runId}` : term?.name || term?.program?.name || addr;
    const fullName = cleanText(labels["ork.name"] || fallbackName, 120);
    const rawHarness = labels["ork.harness"] || term?.program?.key || "";
    const iconSpec = harnessIconSpec(rawHarness, term?.program);
    const model = cleanText(labels["ork.model"] || "", 60);
    const effort = cleanText(labels["ork.effort"] || "", 20);
    const identity = parseAgentIdentity(fullName, model, effort);
    const status = normalizeStatus(
      labels["ork.state"] === "asking" ? "asking" : term?.status || labelState(labels) || "",
    );
    const quota = quotaForHarness(rawHarness, quotaAccounts);
    return {
      id: `hc:${addr}`,
      depth: term?.parent && inScopeTerminals.has(term.parent) ? 1 : 0,
      shortName: identity.shortName || shortMartianName(fullName, addr),
      fullName,
      rawHarness: cleanText(rawHarness, 32),
      harness: harnessLabel(rawHarness),
      icon: iconSpec.icon,
      iconTint: iconSpec.tint,
      model,
      effort,
      task: cleanText(
        labels["ork.focus"] ||
          cleanTerminalTaskTitle(term?.title || "", effectiveCwd, effectiveBranch),
        300,
      ),
      status,
      terminal: addr,
      pane: paneByTerminal.get(addr)?.pane || "",
      hasPane: paneByTerminal.has(addr),
      pinned: Boolean(term?.pinned),
      session,
      runId,
      cwd: effectiveCwd,
      branch: effectiveBranch,
      startedAt: agentLifetimeSince(term),
      colorKey: martianColorKey(fullName),
      botIcon: botIconForStatus(status),
      isMartian: identity.isMartian,
      modelShort: identity.modelShort,
      effortLabel: identity.effortLabel,
      effortLevel: identity.effortLevel,
      quotaPct: quota ? quota.pct : null,
      quotaReset: quota ? quota.reset : "",
    };
  });
}

export function agentDirectory({
  space,
  allSpaces,
  terminals: rawTerminals = [],
  panes = [],
  agents = [],
  peers = [],
} = {}) {
  const live = new Map(agents.map((a) => [a.address, a]));
  const tabs = new Set((space?.tabs || []).map((tab) => tab.id));
  const physical = new Map(rawTerminals.map((term) => [term.address, term]));
  const restored = restoredChildren(rawTerminals, physical, live);
  const terminals = rawTerminals.flatMap((term) => {
    if (restored.get(term.address)) return [];
    const child = restored.get(term.parent);
    return child?.address === term.address ? child : term;
  });
  const byTerminal = new Map(terminals.map((term) => [term.address, term]));
  const paneTabs = new Map(panes.map((pane) => [pane.terminal, pane.tab]));
  const folder = space?.folder?.replace(/\/+$/u, "");

  function inSpace(terminal, cwd) {
    if (allSpaces || !space) return true;
    const seen = new Set();
    while (terminal && !seen.has(terminal)) {
      seen.add(terminal);
      const owner = live.get(terminal)?.space;
      if (owner) return owner === space.id;
      const tab = paneTabs.get(terminal);
      if (tab) return tabs.has(tab);
      const term = physical.get(terminal);
      const label = term?.labels?.["herdr.space"];
      if (label) return label === space.id;
      terminal = term?.parent;
    }
    return Boolean(folder && (cwd === folder || cwd?.startsWith(`${folder}/`)));
  }

  const peerBySession = new Map(peers.filter((p) => p.session).map((p) => [p.session, p]));
  const peerByRun = new Map(peers.filter((p) => p.runId != null).map((p) => [p.runId, p]));
  const addressBySession = new Map();
  const addressByRun = new Map();
  // An agent with a pane of its own is a session. Until that is known, `ork status` lists its run.
  const tasks = new Set();
  for (const term of terminals) {
    if (term?.machine || term?.address?.includes("/")) continue;
    if (term.labels?.["ork.task"]) tasks.add(String(term.labels["ork.task"]));
    const session = term.labels?.["ork.session"];
    if (session) addressBySession.set(session, addressBySession.has(session) ? null : term.address);
    const rawRun = term.labels?.["ork.run"];
    if (rawRun && /^\d+$/u.test(String(rawRun))) {
      const rId = Number(rawRun);
      addressByRun.set(rId, addressByRun.has(rId) ? null : term.address);
    }
  }

  const rows = [];
  const linked = new Set();
  const seenSessions = new Set();
  const seenRuns = new Set();

  function add(row) {
    const address = row.terminal || "";
    const direct = restored.get(address)?.address || address;
    const directTerm = byTerminal.get(direct);
    const isRemote = Boolean(row.machine || directTerm?.machine || direct?.includes("/"));
    // Runs and sessions from `ork status` belong strictly to the local machine.
    // Never join a remote terminal (`ork.run` or `ork.session`) with a local run or session.
    const peer = isRemote
      ? null
      : (row.session && peerBySession.get(row.session)) ||
        (row.runId != null && peerByRun.get(row.runId)) ||
        null;
    const session = row.session || peer?.session || "";
    const runId = row.runId ?? peer?.runId ?? null;
    const boundSession = directTerm?.labels?.["ork.session"];
    const boundRun = directTerm?.labels?.["ork.run"] ? Number(directTerm.labels["ork.run"]) : null;
    let terminal = direct;
    if (!isRemote && session) {
      const match = addressBySession.get(session);
      terminal = boundSession === session && direct ? direct : match || (boundSession ? "" : direct);
    } else if (!isRemote && runId !== null) {
      const match = addressByRun.get(runId);
      terminal = boundRun === runId && direct ? direct : match || (boundRun != null ? "" : direct);
    }

    if (
      (terminal && linked.has(terminal)) ||
      (!terminal && !isRemote && session && seenSessions.has(session)) ||
      (!terminal && !isRemote && runId !== null && seenRuns.has(runId))
    ) {
      return;
    }
    if (terminal) linked.add(terminal);
    if (!isRemote && session) seenSessions.add(session);
    if (!isRemote && runId !== null) seenRuns.add(runId);

    const term = byTerminal.get(terminal);
    const agent = live.get(terminal);
    const cwd = row.cwd || peer?.cwd || term?.cwd || "";
    if (!inSpace(terminal, cwd)) return;

    const fullName = peer?.name || row.fullName || "agent";
    const model = row.model || peer?.model || term?.labels?.["ork.model"] || "";
    const matching = !peer?.model || peer.model === model;
    const effort = shownEffort(row.effort || term?.labels?.["ork.effort"], matching ? peer : null);
    const identity = parseAgentIdentity(fullName, model, effort);
    const paneName = cleanText(agent?.pane_name, 120);
    const onLabel = labelState(term?.labels);
    const rawStatus =
      peer?.status === "blocked" || onLabel === "asking"
        ? "blocked"
        : agent?.status || term?.status || onLabel || peer?.status || row.status;
    const status = normalizeStatus(rawStatus, peer?.asking);
    const waits = status === "working" && isWaiting(term?.labels);
    // Only the start of a run is known, not since when it waits or is blocked.
    const hasBegunLater = waits || (runId !== null && onLabel === "blocked");
    const since = agent?.since ?? term?.status_ms ?? (hasBegunLater ? null : peer?.since);
    const startedAt =
      agentLifetimeSince(row) ?? agentLifetimeSince(peer) ?? agentLifetimeSince(term);
    const subs = subAgentsOf(peer, term);
    const labelAgentCount = Number(term?.labels?.["ork.agents"]) || 0;
    const subAgentCount = Math.max(subs.length, labelAgentCount);
    const callerPeer = !term?.parent && peer?.caller ? peers.find((p) => p.name === peer.caller) : null;
    const callerTerminal = (callerPeer?.session && addressBySession.get(callerPeer.session)) || "";
    const parentTerminal =
      (term?.parent && term.parent !== terminal ? term.parent : "") || callerTerminal;
    const id = JSON.stringify([terminal, session || (runId !== null ? `run:${runId}` : fullName)]);

    rows.push({
      ...row,
      kind: peer?.kind || row.kind || (runId !== null ? "run" : "session"),
      fullName,
      shortName: paneName || identity.shortName || row.shortName,
      modelShort: identity.modelShort || row.modelShort || "",
      effortLabel: identity.effortLabel || row.effortLabel || "",
      effortLevel: identity.effortLevel ?? row.effortLevel ?? 0,
      colorKey: martianColorKey(fullName),
      botIcon: botIconForStatus(status),
      terminal,
      machine: term?.machine || (terminal.includes("/") ? terminal.split("/", 1)[0] : null),
      parentTerminal,
      depth: parentTerminal ? 1 : row.depth || 0,
      session,
      runId,
      runKind: peer?.runKind || row.runKind || "",
      name: peer?.name || term?.labels?.["ork.name"] || "",
      hasPane: paneTabs.has(terminal),
      cwd,
      id,
      key: id,
      space: agent?.space_name || "",
      status,
      waits,
      update: workerUpdate(term?.labels),
      since,
      startedAt,
      subAgents: subs,
      subAgentCount,
      ...agentReport(term, status, since),
      branch: row.branch || peer?.branch || "",
      task:
        cleanText(term?.labels?.["ork.focus"] || "", 300) ||
        peer?.rawFocus ||
        row.task ||
        peer?.focus ||
        "",
      model,
    });
  }

  for (const extra of buildTerminalRows({ terminals, panes })) add(extra);
  for (const peer of peers) {
    if (peer.runId != null && tasks.has(String(peer.runId))) continue;
    const icon = harnessIconSpec(peer.harness);
    add({
      kind: peer.kind,
      session: peer.session,
      runId: peer.runId ?? null,
      runKind: peer.runKind || "",
      shortName: shortMartianName(peer.name, "agent", peer.model),
      fullName: peer.name,
      icon: icon.icon,
      iconTint: icon.tint,
      harness: harnessLabel(peer.harness),
      model: peer.model,
      effort: peer.effort,
      status: peer.status,
      cwd: peer.cwd,
      branch: peer.branch,
      startedAt: peer.startedAt ?? null,
    });
  }
  return { rows };
}
