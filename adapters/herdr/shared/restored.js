// Share the result, never the process list. Each match belongs to one shell and session.
import { panes, setShared, shared, terminals } from "herdr";
import { resolvePaneStatus } from "./pane-model.js";

const KEY = "ork.restoredShells";
const codex = { key: "codex", name: "Codex", agent: true, shell: false, icon: "icons/codex.svg" };
export const resumed = (pane) => ({ ...pane, app: "codex", resumed: true, program: codex });

export function publishShell(target, live) {
  const records = { ...shared(KEY) };
  const prev = records[target.terminal];
  if (!live && !prev) return;
  if (live && prev?.pid === target.pid && prev.session === target.session && Date.now() - prev.at < 30000) return;
  for (const [id, record] of Object.entries(records)) {
    if (id === target.terminal || Date.now() - record.at > 60000) delete records[id];
  }
  if (live) records[target.terminal] = { pid: target.pid, session: target.session, at: Date.now() };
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
    if (term?.state !== "live" || match.pid !== (term.foreground?.pid || term.pid)
      || match.session !== term.labels?.["ork.session"] || term.labels?.["ork.harness"] !== "codex") return pane;
    const labels = term.labels;
    return { ...resumed(pane), title: labels["ork.focus"] || pane.title,
      status: resolvePaneStatus(pane.status, labels["ork.state"]) || "live" };
  });
}
