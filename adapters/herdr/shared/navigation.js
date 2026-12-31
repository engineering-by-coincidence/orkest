// Derived from Herdr's sheet-tabs and sheet-side mods (Apache-2.0); changed.
// The terminal, including its machine prefix, owns the labels. A tab can have several agents.
import { agents, focused, shared, spaces, terminals } from "herdr";
import { backgroundTask } from "./background-task.js";
import { cleanText, isRemoteTerminal, shortMartianName } from "./identity.js";
import { isAgentPane, paneContext, resolvePaneStatus } from "./pane-model.js";
import { confirmedPanes } from "./restored.js";
import { isWaiting, workerUpdate } from "./worker.js";

export const contextLine = (...parts) => [...new Set(parts.filter(Boolean))].join(" · ");

// Shell integration can leave the entire agent invocation in the OSC title until the first turn.
function isLaunch(text) {
  return /^(?:env\s+)?[A-Za-z_]\w*=/u.test(text) ||
    /^(?:(?:env|exec|command)\s+)*(?:claude(?:-code)?|codex|agy|gemini|opencode|kiro-cli)(?:$|\s+-(?:-|[a-z])|\s+resume\b)/iu.test(text);
}

function taskTitle(title, program, address) {
  const raw = cleanText(title, 300).replace(/^\[ [!.] \] /u, "").replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}~/]+/u, "");
  if (isLaunch(raw) || /^[~/]|^[A-Za-z]:\\|^[^/\s]+@[^:\s]+:|^t\d+$/u.test(raw)) return "";
  const name = raw.replace(/\s*\|\s*[0-9a-f]{6,}[0-9a-f-….]*$/iu, "").trim();
  if ([program?.name, program?.key, address].some((s) => s?.toLowerCase() === name.toLowerCase())) return "";
  return name;
}

export function navigationPanes(nativeAgents = agents()) {
  const panes = confirmedPanes();
  const list = terminals();
  const focus = focused();
  const byAddress = new Map(nativeAgents.map((a) => [a.address, a]));
  const sessions = shared("ork.telemetry")?.agentsBySession;
  return panes.map((source) => {
    const { paneInfo: pane, liveTerm: term } = paneContext(source, focus, list, panes);
    const active = !term?.state || term.state === "live";
    const labels = active ? term?.labels ?? {} : {};
    const native = byAddress.get(pane.terminal);
    if (!active || !(native || isAgentPane(pane, labels))) {
      return isLaunch(cleanText(pane.title)) ? { ...pane, title: "" } : pane;
    }
    return describeAgent(pane, term, native, sessions);
  });
}

function describeAgent(pane, term, native, sessions) {
  const labels = term?.labels ?? {};
  const program = native?.program || pane.program;
  const local = !isRemoteTerminal(pane) && !term?.machine;
  const session = local && labels["ork.session"] && sessions?.[labels["ork.session"]];
  const name = taskTitle(term?.name, program, pane.terminal);
  const full = cleanText(labels["ork.name"] || session?.fullName || name);
  const run = labels["ork.run"] && "run " + labels["ork.run"];
  const alias = pane.name || native?.pane_name || shortMartianName(full, "") || run;
  const live = [pane.title, native?.title, term?.title].map((s) => taskTitle(s, program, pane.terminal)).find(Boolean);
  const task = [labels["ork.focus"], session?.task, live].map((s) => cleanText(s, 300)).find((s) => s && !isLaunch(s));
  const status = resolvePaneStatus(native?.status || pane.status, labels["ork.state"]) || "live";
  return { ...pane, title: live, status, program, pinned: Boolean(labels["herdr.pinned"]),
    agent: { full, alias, task, live, model: labels["ork.model"], name,
      update: workerUpdate(labels), waits: status === "working" && isWaiting(labels) } };
}

export function describeHelper(term) {
  const name = term.name || term.template;
  const pane = { terminal: term.address, program: term.program, status: term.status, name, peek: true };
  if (term.program?.agent) return describeAgent(pane, term);
  // A restored shell can keep an agent's labels while its title contains a full command.
  const helper = describeAgent(pane, { ...term, title: "" });
  helper.agent.task ||= backgroundTask(term);
  return helper;
}

// A helper without a pane belongs to its nearest ancestor with a pane, possibly on another machine.
export function helperDestinations(panes, owner) {
  const hosts = new Map(panes.filter((p) => p.terminal).map((p) => [p.terminal, p]));
  const live = terminals().filter((t) => t.state === "live");
  const byAddress = new Map(live.map((t) => [t.address, t]));
  const helpers = [];
  for (const term of live) {
    if (!term.parent || hosts.has(term.address)) continue;
    const seen = new Set([term.address]);
    let parent = term.parent;
    while (parent && !hosts.has(parent) && !seen.has(parent)) {
      seen.add(parent);
      parent = byAddress.get(parent)?.parent;
    }
    const host = hosts.get(parent);
    if (!host || (owner && host.terminal !== owner)) continue;
    helpers.push({ ...describeHelper(term), tab: host.tab });
  }
  return helpers;
}

// Herdr's native list omits agents that have yet to send a status report.
export function visibleAgents() {
  const native = agents();
  const byAddress = new Map(native.map((a) => [a.address, a]));
  const all = spaces();
  for (const p of navigationPanes(native)) {
    if (!p.terminal || !p.agent) continue;
    const space = all.find((s) => s.tabs.some((tab) => tab.id === p.tab));
    const tab = space?.tabs.find((t) => t.id === p.tab);
    byAddress.set(p.terminal, {
      ...p, address: p.terminal, pane_name: p.name, space: space?.id, space_name: space?.name, tab_name: tab?.name, seq: 0,
      ...byAddress.get(p.terminal), status: p.status,
    });
  }
  return [...byAddress.values()];
}

export function agentTitle(pane, tab) {
  return pane.agent.task || pane.agent.alias || (pane.program?.name || "Agent") + " " + (tab.index || tab.name);
}

export function tabContext(space, tab, panes) {
  const members = panes.filter((p) => p.tab === tab.id);
  const lead = members.find((p) => p.agent) || members[0];
  const program = lead?.program;
  const custom = tab.named && tab.name !== program?.name ? tab.name : "";
  const host = space.machine || (lead?.terminal?.includes("/") ? lead.terminal.split("/")[0] : "Local");
  const location = contextLine(space.name, host);
  if (members.length > 1) {
    // A split is one destination. Focus changes inside it must not rename the whole tab.
    const labels = members.map((p) => p.name || p.agent?.alias || p.agent?.task || p.program?.name || p.title || "Terminal");
    const count = members.length + " panes";
    const summary = labels.length > 2 ? labels[0] + " +" + (labels.length - 1) : labels.join(" + ");
    const name = custom || (new Set(labels).size === 1 ? labels[0] + " · " + count : summary);
    const tasks = members.map((p, i) => contextLine(labels[i], p.agent?.task));
    const split = { ...program, icon: "mods/pane/split-right.svg", tint: true };
    return { name, hint: contextLine(custom, location, count, ...tasks), location, program: split };
  }
  const agent = lead?.agent;
  const base = custom || program?.name || "Terminal";
  if (!agent) return { program, name: base, hint: base };
  const title = agentTitle(lead, tab);
  const name = custom || title;
  const hint = contextLine(custom, title, agent.full || agent.alias, space.name, host, program?.name);
  return { program, name, hint, location };
}
