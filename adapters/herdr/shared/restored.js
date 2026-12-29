// Share the result, never the process list. Each match belongs to one shell and session.
import { panes, setShared, shared, terminals } from "herdr";
import { canonicalHarness } from "./identity.js";
import { resolvePaneStatus } from "./pane-model.js";

const KEY = "ork.restoredShells";
const codex = { key: "codex", name: "Codex", agent: true, shell: false, icon: "icons/codex.svg" };
const claude = { key: "claude", name: "Claude Code", agent: true, shell: false, icon: "icons/claude.svg" };
export const resumed = (pane, app) => ({ ...pane, app, resumed: true, program: app === "claude-code" ? claude : codex });

export function publishShell(target, live) {
  const records = { ...shared(KEY) };
  const prev = records[target.terminal];
  if (!live && !prev) return;
  const { pid, created, harness, session } = target;
  if (live && prev?.pid === pid && prev.created === created && prev.harness === harness &&
    prev.session === session && Date.now() - prev.at < 30000) return;
  for (const [id, record] of Object.entries(records)) {
    if (id === target.terminal || Date.now() - record.at > 60000) delete records[id];
  }
  if (live) records[target.terminal] = { pid, created, harness, session, at: Date.now() };
  setShared(KEY, records);
}

export function confirmedPanes() {
  const records = shared(KEY);
  const list = panes();
  if (!records || !Object.keys(records).length) return list;
  const all = terminals();
  return list.map((pane) => {
    const match = records[pane.terminal];
    if (!pane.program?.shell || !match || Date.now() - match.at > 60000) return pane;
    const term = all.find((t) => t.address === pane.terminal);
    if (term?.state !== "live" || term.status || term.program?.agent || term.labels?.["ork.run"] ||
      match.pid !== (term.foreground?.pid || term.pid) || match.created !== term.created_ms ||
      match.session !== term.labels?.["ork.session"] || match.harness !== canonicalHarness(term.labels?.["ork.harness"])) return pane;
    const labels = term.labels;
    return { ...resumed(pane, match.harness), title: labels["ork.focus"] || pane.title,
      status: resolvePaneStatus(pane.status, labels["ork.state"]) || "live" };
  });
}
