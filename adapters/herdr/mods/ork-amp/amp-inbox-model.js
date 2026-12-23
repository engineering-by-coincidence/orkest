// Hierarchical sub-agent inbox tree, urgency promotion, and space-grouped section builder for `ork-amp`.

import { agents, focused, shared, spaces } from "herdr";

import { SNOOZES_STORAGE_KEY } from "./amp-widgets.js";
import { parseJsonSafe } from "./shared/controller.js";
import { compactModelLabel, repoBasename } from "./shared/identity.js";
import {
  activeTerminal,
  attentionInbox,
  groupInbox,
  monitorRows,
} from "./shared/model.js";

function synthesizeNativeSubRows(parentRow, nativeSubs) {
  if (!Array.isArray(nativeSubs) || nativeSubs.length === 0) return [];
  return nativeSubs.map((sub, idx) => {
    const rawSt = sub?.status || "working";
    const status =
      rawSt === "stopped" ? "idle" : rawSt === "unknown" ? "working" : rawSt;
    const shortName = sub?.name || sub?.kind || sub?.id || `sub-${idx + 1}`;
    const subId = `${parentRow.id}:sub:${sub?.id || idx}`;
    return {
      id: subId,
      key: subId,
      kind: "subagent",
      shortName,
      fullName: sub?.name || sub?.id || shortName,
      harness: parentRow.harness,
      icon: parentRow.icon,
      iconTint: parentRow.iconTint,
      model: sub?.model || "",
      modelShort: compactModelLabel(sub?.model || ""),
      task: sub?.task || sub?.description || "",
      status,
      since: sub?.since ?? null,
      startedAt: sub?.startedAt ?? null,
      cwd: parentRow.cwd || "",
      branch: parentRow.branch || "",
      space: parentRow.space || "",
      terminal: "",
      session: "",
      hasPane: false,
      current: false,
      isSubAgent: true,
      parentName: parentRow.shortName,
      nested: true,
      treeLines: [],
      subAgents: [],
    };
  });
}

export function buildAmpInboxModel(view) {
  const directory = view.directory();
  const query = view.agentSearch.value();
  const rows = monitorRows(directory.rows, view.statusFilter, query);
  const current = activeTerminal(focused());
  for (const row of rows) row.current = Boolean(current && current === row.terminal);

  const dirRowByTerminal = new Map();
  for (const row of directory.rows) {
    if (row.terminal) dirRowByTerminal.set(row.terminal, row);
  }
  const visibleRowByTerminal = new Map();
  for (const row of rows) {
    if (row.terminal) visibleRowByTerminal.set(row.terminal, row);
  }

  const nativeSubsByRowId = new Map();
  const childrenByParent = new Map();
  for (const row of rows) {
    if (Array.isArray(row.subAgents) && row.subAgents.length > 0) {
      nativeSubsByRowId.set(row.id, row.subAgents);
    }
    const { parentTerminal } = row;
    row.isSubAgent = Boolean(parentTerminal || (row.depth || 0) > 0);
    row.parentName = parentTerminal ? dirRowByTerminal.get(parentTerminal)?.shortName || "" : "";
    row.nested = false;
    row.treeLines = [];
    row.subAgents = [];
    row.helpersFolded = false;
    row.helpersForced = false;
    if (
      parentTerminal &&
      visibleRowByTerminal.has(parentTerminal) &&
      parentTerminal !== row.terminal
    ) {
      if (!childrenByParent.has(parentTerminal)) childrenByParent.set(parentTerminal, []);
      childrenByParent.get(parentTerminal).push(row);
    }
  }

  const urgencyRank = (st) =>
    st === "blocked" ? 3 : st === "working" ? 2 : st === "done" ? 1 : 0;
  for (const kids of childrenByParent.values()) {
    kids.sort(
      (a, b) =>
        urgencyRank(b.status) - urgencyRank(a.status) || a.shortName.localeCompare(b.shortName),
    );
  }

  const nestedIds = new Set();
  const collectSubTree = (parentRow, lead = [], visited = new Set()) => {
    const parentTerminal = parentRow.terminal;
    if (parentTerminal && visited.has(parentTerminal)) return [];
    if (parentTerminal) visited.add(parentTerminal);
    const termKids = parentTerminal ? childrenByParent.get(parentTerminal) || [] : [];
    const childSessions = new Set(termKids.map((k) => k.session).filter(Boolean));
    const nativeKids = synthesizeNativeSubRows(
      parentRow,
      (nativeSubsByRowId.get(parentRow.id) || []).filter(
        (s) => !(s?.session && childSessions.has(s.session)),
      ),
    );
    const combined = [...termKids, ...nativeKids];
    return combined.flatMap((kid, idx) => {
      if (nestedIds.has(kid.id)) return [];
      nestedIds.add(kid.id);
      const last = idx === combined.length - 1;
      kid.nested = true;
      kid.treeLines = [...lead, last ? "└" : "├"];
      kid.key = kid.key || kid.id;
      const deeper = kid.terminal
        ? collectSubTree(kid, [...lead, last ? "" : "│"], visited)
        : [];
      return [kid, ...deeper];
    });
  };

  const topRows = rows.filter(
    (row) => !(row.parentTerminal && visibleRowByTerminal.has(row.parentTerminal)),
  );
  for (const row of topRows) {
    const subs = collectSubTree(row);
    row.subAgents = subs;
    const forced = subs.some(
      (sub) => sub.status === "blocked" || sub.current || sub.key === view.inboxKey,
    );
    row.helpersForced = forced;
    row.helpersFolded = !forced && view.foldedHelpers.has(row.id);
  }
  for (const row of rows) {
    if (!nestedIds.has(row.id) && !topRows.includes(row)) topRows.push(row);
  }

  const snoozes = parseJsonSafe(localStorage.getItem(SNOOZES_STORAGE_KEY)) || {};
  const grouped = groupInbox(
    topRows,
    attentionInbox(topRows, agents(), snoozes),
    view.openGroups.idle,
    view.inboxKey,
  );

  const subTopUrgency = (row) =>
    (row.subAgents || []).reduce((best, sub) => Math.max(best, urgencyRank(sub.status)), 0);
  const promotedToWaiting = [];
  const promotedToWorking = [];
  grouped.idle = grouped.idle.filter((row) => {
    const subRank = subTopUrgency(row);
    if (subRank >= 3) {
      promotedToWaiting.push(row);
      return false;
    }
    if (subRank >= 2) {
      promotedToWorking.push(row);
      return false;
    }
    return true;
  });
  grouped.active = grouped.active.filter((row) => {
    if (subTopUrgency(row) >= 3) {
      promotedToWaiting.push(row);
      return false;
    }
    return true;
  });
  if (promotedToWaiting.length) grouped.waiting = [...grouped.waiting, ...promotedToWaiting];
  if (promotedToWorking.length) grouped.active = [...grouped.active, ...promotedToWorking];

  for (const item of [...grouped.waiting, ...grouped.recent, ...grouped.snoozed]) {
    item.eventKey = item.key;
    item.key = item.id;
  }

  const isEffectivelyWorking = (row) =>
    row.status === "working" || (row.subAgents || []).some((sub) => sub.status === "working");
  const rawSections = [];
  if (view.allSpaces) {
    if (grouped.waiting.length) {
      rawSections.push(["waiting", "Needs you", grouped.waiting, true, null]);
    }
    const activeSpaceName = view.activeSpace()?.name || "";
    const allSpacesList = spaces();
    const spaceColors = shared("space.colors") || {};
    const colorByName = new Map();
    for (const sp of allSpacesList) {
      const tok = spaceColors[sp.id];
      if (sp.name && tok) colorByName.set(sp.name, tok);
    }
    const bySpace = new Map();
    const orderedRest = [
      ...grouped.recent,
      ...grouped.active.filter((row) => isEffectivelyWorking(row)),
      ...grouped.active.filter((row) => !isEffectivelyWorking(row)),
      ...grouped.idle,
    ];
    for (const row of orderedRest) {
      const label = row.space || repoBasename(row.cwd) || "Other";
      let bucket = bySpace.get(label);
      if (!bucket) {
        bucket = { label, items: [], hasActive: false, isCurrentSpace: label === activeSpaceName };
        bySpace.set(label, bucket);
      }
      if (
        row.status === "working" ||
        row.status === "done" ||
        row.status === "blocked" ||
        (row.subAgents || []).some((sub) => sub.status !== "idle")
      ) {
        bucket.hasActive = true;
      }
      bucket.items.push(row);
    }
    const sortedSpaces = [...bySpace.values()].sort((a, b) => {
      if (a.isCurrentSpace !== b.isCurrentSpace) return a.isCurrentSpace ? -1 : 1;
      if (a.hasActive !== b.hasActive) return a.hasActive ? -1 : 1;
      return a.label.localeCompare(b.label);
    });
    for (const bucket of sortedSpaces) {
      const id = "space-" + bucket.label.toLowerCase().replace(/[^a-z0-9]+/gu, "-");
      const initial = Boolean(
        bucket.isCurrentSpace ||
          bucket.hasActive ||
          query ||
          view.statusFilter ||
          bucket.items.some(
            (item) =>
              item.key === view.inboxKey ||
              (item.subAgents || []).some((sub) => sub.key === view.inboxKey),
          ),
      );
      rawSections.push([
        id,
        bucket.label,
        bucket.items,
        initial,
        colorByName.get(bucket.label) || null,
      ]);
    }
    if (grouped.snoozed.length) {
      rawSections.push(["snoozed", "Snoozed", grouped.snoozed, false, null]);
    }
  } else {
    for (const entry of [
      ["waiting", "Needs you", grouped.waiting, true, null],
      ["recent", "Recent completions", grouped.recent, true, null],
      [
        "working",
        "In progress",
        grouped.active.filter((row) => isEffectivelyWorking(row)),
        true,
        null,
      ],
      [
        "completed",
        "Earlier completions",
        grouped.active.filter((row) => !isEffectivelyWorking(row)),
        true,
        null,
      ],
      ["idle", "Idle", grouped.idle, grouped.expanded, null],
      ["snoozed", "Snoozed", grouped.snoozed, false, null],
    ]) {
      if (entry[2].length) rawSections.push(entry);
    }
  }

  const sections = rawSections.map(([id, title, items, initial, colorToken]) => {
    const visibleItems = items.flatMap((row) => [
      row,
      ...(row.helpersFolded ? [] : row.subAgents || []),
    ]);
    const subAgentCount = items.reduce((sum, row) => sum + (row.subAgents?.length || 0), 0);
    return {
      id,
      title,
      items,
      visibleItems,
      subAgentCount,
      colorToken,
      open: view.openGroups[id] ?? initial,
    };
  });
  const visible = sections.filter((section) => section.open && section.id !== "snoozed")
    .flatMap((section) => section.visibleItems);
  return {
    rows,
    sections,
    visible,
    current,
    totalBlocked: directory.rows.filter((r) => r.status === "blocked").length,
  };
}
