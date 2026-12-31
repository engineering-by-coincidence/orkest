// Attention inbox grouping, status counts, notification transitions, and poll backoff.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import { isRemoteTerminal, normalizeStatus } from "./identity.js";

export function attentionInbox(rows, agents = [], snoozes = {}, now = Date.now()) {
  const byAddress = new Map(agents.map((agent) => [agent.address, agent]));
  const inbox = { waiting: [], recent: [], snoozed: [] };
  for (const row of rows) {
    const agent = byAddress.get(row.terminal);
    const status =
      row.status === "blocked" ? "blocked" : normalizeStatus(agent?.status || row.status);
    const isWaiting = status === "blocked";
    const since = agent?.since ?? row.since;
    const isRecent =
      status === "done" && Number.isFinite(since) && since <= now && now - since < 60 * 60_000;
    if (!isWaiting && !isRecent) continue;
    const key = JSON.stringify([row.terminal, row.session || row.fullName, status, since, row.update || row.task]);
    const item = {
      ...row,
      status: isWaiting ? "blocked" : status,
      key,
      since,
      space: agent?.space_name || row.space || "",
      until: snoozes[key],
    };
    if (item.until > now) inbox.snoozed.push(item);
    else if (isWaiting) inbox.waiting.push(item);
    else inbox.recent.push(item);
  }
  inbox.waiting.sort((a, b) => (a.since || Infinity) - (b.since || Infinity));
  inbox.recent.sort((a, b) => b.since - a.since);
  return inbox;
}

export function groupInbox(rows, inbox, idleExpanded, selectedKey) {
  const promoted = [...inbox.waiting, ...inbox.recent];
  const handled = new Set([...promoted, ...inbox.snoozed].map((item) => item.id));
  const others = rows.filter((row) => !handled.has(row.id));
  const idle = others.filter((row) => row.status === "idle");
  const active = others.filter((row) => row.status !== "idle");
  const expanded =
    idle.some((row) => row.key === selectedKey) ||
    (idleExpanded ??
      (idle.length <= 3 ||
        idle.some((row) => row.current) ||
        promoted.length + active.length === 0));
  return {
    ...inbox,
    active,
    idle,
    expanded,
    visible: [...promoted, ...active, ...(expanded ? idle : [])],
  };
}

export function summarizeCounts(rows) {
  const counts = { total: 0, working: 0, blocked: 0, done: 0, idle: 0 };
  for (const row of Array.isArray(rows) ? rows : []) {
    counts.total += 1;
    counts[["blocked", "working", "done"].includes(row.status) ? row.status : "idle"] += 1;
  }
  return counts;
}

export function detectNotificationTransitions(previousMap, rows) {
  const notifications = [];
  const nextMap = new Map();
  for (const row of Array.isArray(rows) ? rows : []) {
    const key = row.terminal || row.session || (row.runId != null ? `run:${row.runId}` : row.id);
    if (!key) continue;
    nextMap.set(key, row.status);
    if (!(previousMap instanceof Map) || previousMap.size === 0) continue;
    const prev = previousMap.get(key);
    if (prev === row.status) continue;
    if (row.status === "blocked") {
      notifications.push({
        key,
        title: `${row.shortName} needs attention`,
        body: row.update || row.task || `${row.harness} is waiting for input`,
        level: "warning",
        terminal: row.terminal,
      });
    } else if (row.status === "done" && prev === "working") {
      notifications.push({
        key,
        title: `${row.shortName} finished`,
        body: row.task || `${row.harness} completed its turn`,
        level: "success",
        terminal: row.terminal,
      });
    }
  }
  return { nextMap, notifications };
}

export function nextPollDelayMs({
  mode = "agents",
  hasActive = false,
  hasFailure = false,
  changed = false,
  idleStep = 0,
} = {}) {
  if (mode === "usage" || hasActive || changed) return 5000;
  if (hasFailure) return 10_000;
  const idleDelays = [10_000, 20_000, 30_000];
  const step = Number.isFinite(idleStep) ? Math.trunc(idleStep) : 0;
  return idleDelays[Math.min(Math.max(0, step - 1), idleDelays.length - 1)];
}

export function formatTerminalRows(snapshot, maxLines = 28) {
  if (!snapshot || !Array.isArray(snapshot.rows)) return [];
  const lines = snapshot.rows.map((row) =>
    Array.isArray(row?.cells) ? row.cells.map((cell) => cell?.text || " ").join("").trimEnd() : "",
  );
  while (lines.length > 0 && !lines.at(-1)) lines.pop();
  return lines.slice(-maxLines);
}

export function monitorRows(rows, status, query) {
  const needle = String(query || "").trim().toLowerCase();
  return rows.filter((row) => {
    if (status && row.status !== status) return false;
    return (
      !needle ||
      [
        row.shortName,
        row.fullName,
        row.task,
        row.update,
        row.activity,
        row.attention,
        row.space,
        row.cwd,
        row.model,
        row.branch,
      ].some((text) => text?.toLowerCase().includes(needle))
    );
  });
}

// A common project or branch does not mean the sessions use the same files.
// Keep the original path for comparison. Display strings can be truncated.
export function sharedCheckouts(sessions, rows) {
  const local = new Map();
  for (const row of rows) {
    if (row.session && !isRemoteTerminal(row)) {
      local.set(row.session, local.has(row.session) ? null : row);
    }
  }
  const byTree = new Map();
  for (const s of sessions) {
    const row = local.get(s?.id);
    if (!row || typeof s.worktree !== "string" || !s.worktree) continue;
    // Outside Git the directory itself stands for both. A detached checkout still has its own project.
    if (!s.branch && (!s.project || s.project === s.worktree)) continue;
    if (normalizeStatus(s.state, s.asking) !== "working") continue;
    const group = byTree.get(s.worktree) || { path: s.worktree, project: s.project, branch: s.branch, members: [] };
    group.members.push(row);
    byTree.set(s.worktree, group);
    local.delete(s.id);
  }
  return [...byTree.values()].filter((g) => g.members.length > 1)
    .sort((a, b) => b.members.length - a.members.length || a.path.localeCompare(b.path));
}
