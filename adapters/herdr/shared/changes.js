// What a poll does with the agents that it finds: when to ask again, notifications and the badge.
import { notify, setBadge, terminals } from "herdr";
import { detectNotificationTransitions, summarizeCounts } from "./inbox.js";

export function noteChanges(view, isBusy) {
  const { rows } = view.directory(true);
  const activityKey = JSON.stringify(
    rows.map((row) => [row.terminal, row.session, row.runId, row.status, row.activity, row.attention,
      row.update, row.task, row.current]),
  );
  const isChanged = activityKey !== view.lastActivityKey;
  view.lastActivityKey = activityKey;
  view.lastRows = rows;
  view.pollChanged = isChanged;
  const counts = summarizeCounts(rows);
  const isActive = isChanged || isBusy || counts.working > 0 || counts.blocked > 0;
  view.pollBackoffStep = isActive ? 0 : Math.min(4, (view.pollBackoffStep || 0) + 1);

  const { nextMap, notifications } = detectNotificationTransitions(view.lastStatusMap, rows);
  view.lastStatusMap = nextMap;
  const nativeAgents = new Set(terminals().filter((term) => term.status).map((term) => term.address));
  for (const { title, body, level, terminal } of notifications) {
    if (nativeAgents.has(terminal)) continue;
    const action = terminal && { action: { name: "agent.focus", args: { terminal } } };
    notify({ title, body, level, ...action });
  }

  const nextBadge = counts.blocked > 0 ? String(counts.blocked) : null;
  if (nextBadge === view.lastBadge) return;
  view.lastBadge = nextBadge;
  setBadge(nextBadge);
}
