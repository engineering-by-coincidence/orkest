// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Shared sidebar and tab-bar layout helpers for `ork-tabs` (and alternate skins).

import { window as herdrWindow, layout, layoutOptions, run, setShared, shared, terminals } from "herdr";

export const SIDEBAR = Object.freeze({ id: "sidebar" });
export const DEFAULT_SIDEBAR_WIDTH = 268;
const MARGIN = Object.freeze({ id: "sheet-left-margin" });

export function isExpandedWidth(width) {
  return typeof width === "number" && width >= 160;
}

export function railWidth() {
  return herdrWindow()?.platform === "macos" ? 76 : 44;
}

export function sidebarMode() {
  return layoutOptions().sidebar_button === "hide" ? "hide" : "rail";
}

export function sidebarWidthKey(name = shared("layout")) {
  return JSON.stringify(["sidebar.width", name]);
}

export function resizeSidebar(px) {
  run("layout.resize", { ...SIDEBAR, px });
}

export function hideSidebar() {
  run("layout.hide", SIDEBAR);
  run("layout.show", MARGIN);
}

export function showSidebar() {
  run("layout.show", SIDEBAR);
  run("layout.hide", MARGIN);
}

export function rememberWidth(root, sidebar) {
  if (!sidebar || (!sidebar.hidden && isExpandedWidth(sidebar.size?.px))) return;
  const key = sidebarWidthKey();
  if (isExpandedWidth(shared(key))) return;
  const source = root?.cloned_from?.name;
  const inherited = [
    sidebar.size?.px,
    source ? shared(sidebarWidthKey(source)) : null,
    shared("sidebar.width"),
  ].find((w) => isExpandedWidth(w));
  if (inherited !== undefined) setShared(key, inherited);
}

export function findNode(node, id) {
  if (node?.id === id) return node;
  const children = node?.children ?? [];
  for (const child of children) {
    const found = findNode(child, id);
    if (found) return found;
  }
  return null;
}

export function toggleSidebar() {
  const root = layout();
  const sidebar = findNode(root, SIDEBAR.id);
  if (!sidebar) return;
  const width = sidebar.size?.px ?? DEFAULT_SIDEBAR_WIDTH;
  if (sidebar.hidden || !isExpandedWidth(width)) {
    rememberWidth(root, sidebar);
    const remembered = shared(sidebarWidthKey());
    let targetWidth = DEFAULT_SIDEBAR_WIDTH;
    if (isExpandedWidth(width)) targetWidth = width;
    else if (isExpandedWidth(remembered)) targetWidth = remembered;
    resizeSidebar(targetWidth);
    if (sidebar.hidden) showSidebar();
    return;
  }
  setShared(sidebarWidthKey(), width);
  if (sidebarMode() === "hide") hideSidebar();
  else resizeSidebar(railWidth());
}

export function tabLabelMaxWidth(tabWidth, tabCount, isActive, isCompact, shouldSqueeze) {
  let chrome = 72;
  if (shouldSqueeze) chrome = 30;
  else if (isActive) chrome = 92;
  if (!Number.isFinite(tabWidth)) return isActive ? 360 : 220;
  const dragReserve = isCompact ? 0 : 48;
  const usable = Math.max(0, tabWidth - dragReserve);
  const count = Math.max(1, tabCount);
  const singleCap = Math.max(24, tabWidth - (isCompact ? 12 : 24) - chrome);
  if (count === 1) {
    return Math.min(460, singleCap, Math.max(24, usable - chrome));
  }
  const slot = usable / count;
  const share = Math.floor(slot * (isActive ? 1.15 : 0.95)) - chrome;
  const maxCap = isActive ? 340 : 240;
  const minFloor = isActive ? 160 : 130;
  return Math.min(singleCap, Math.max(Math.min(minFloor, singleCap), Math.min(maxCap, share)));
}

export function cleanTitle(raw) {
  return (raw ?? "")
    .replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}]+/u, "")
    .replace(/^\[ [!.] \] /u, "")
    .replace(/\s*\|\s*[0-9a-f]{6,}[0-9a-f-….]*$/iu, "")
    .trim();
}

export function tabLabel(tab, lead) {
  const prog = lead?.program?.name;
  const base = tab.named ? tab.name : prog ?? "Terminal";
  if (!lead?.program?.agent) return base;
  const live = cleanTitle(lead.title);
  const strippedPath = (lead.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, "");
  const isPath = /^[~/]|^[A-Za-z]:\\/u.test(strippedPath);
  const isTelling = Boolean(
    live &&
    live !== lead.terminal &&
    live !== prog &&
    !isPath &&
    !live.includes("@") &&
    live.toLowerCase() !== lead.program.key,
  );
  return (tab.name === prog || !tab.named) && isTelling ? live : base;
}

export function shownPanel(panel, body) {
  return panel && !panel.hidden ? body?.active ?? null : null;
}

export function orkStatusSummary(list = terminals()) {
  let hasBlocked = false;
  for (const term of Array.isArray(list) ? list : []) {
    const labels = term?.labels;
    const isOrkOrAgent = Boolean(
      labels?.["ork.name"] ||
      labels?.["ork.session"] ||
      labels?.["ork.run"] ||
      term?.program?.agent,
    );
    if (!isOrkOrAgent) continue;
    const st =
      labels?.["ork.state"] === "asking"
        ? "blocked"
        : typeof term?.status === "object"
          ? term.status?.state
          : term?.status || labels?.["ork.state"];
    if (st === "blocked") hasBlocked = true;
  }
  const gate = shared("ork.telemetry")?.gateWait;
  const age = Date.now() - gate?.asOf * 1000;
  const waiting = age >= 0 && age < 45_000 ? gate.count : 0;
  const hint = ["Orkest", hasBlocked && "Needs attention", waiting && `${waiting} waiting at the gate`];
  return { hasBlocked, waiting, hint: hint.filter(Boolean).join(" · ") };
}
