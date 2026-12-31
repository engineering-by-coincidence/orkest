// Pure pane context, shell-child restoration, agent-pane detection, and status priority helpers.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import { canonicalHarness } from "./identity.js";

// Herdr exposes `shown` only for the focused pane. An unfocused pane can report
// just the host shell, even while displaying its one resumed child.
function restoredChild(source, host, list, panes) {
  const session = host?.labels?.["ork.session"];
  if (!source?.program?.shell || !session) return null;
  const app = canonicalHarness(source.app || host.labels["ork.harness"]);
  if (!app) return null;
  const matches = list.filter(
    (term) =>
      term.parent === source.terminal &&
      term.state === "live" &&
      term.labels?.["ork.session"] === session &&
      !panes.some((pane) => pane.terminal === term.address) &&
      (term.report?.app ? canonicalHarness(term.report.app) === app : Boolean(source.app)),
  );
  return matches.length === 1 ? matches[0] : null;
}

// A replacement belongs only to its host pane. A floating peek has no pane.
export function paneContext(source, focus, list, panes = []) {
  const host = source?.terminal ? list.find((item) => item.address === source.terminal) : null;
  let liveTerm;
  if (source && focus?.pane === source.pane) {
    if (focus.shown && focus.shown !== source.terminal) {
      liveTerm = list.find((item) => item.address === focus.shown);
    }
  } else {
    liveTerm = restoredChild(source, host, list, panes);
  }
  if (!liveTerm) return { paneInfo: source, liveTerm: host };
  // Resume assigns `ork.session` right away. Carry over only identity until the
  // harness hook sets the rest, never the previous task, status or quota.
  if (
    host?.labels?.["ork.session"] &&
    liveTerm.parent === source.terminal &&
    liveTerm.labels?.["ork.session"] === host.labels["ork.session"]
  ) {
    liveTerm = {
      ...liveTerm,
      labels: {
        "ork.session": host.labels["ork.session"],
        "ork.name": host.labels["ork.name"],
        "ork.harness": host.labels["ork.harness"],
        "ork.model": host.labels["ork.model"],
        "ork.effort": host.labels["ork.effort"],
        ...liveTerm.labels,
      },
    };
  }
  return {
    liveTerm,
    paneInfo: {
      ...source,
      terminal: liveTerm.address,
      name: null,
      title: liveTerm.title,
      cwd: liveTerm.cwd,
      program: liveTerm.program,
      status: liveTerm.status,
    },
  };
}

export function isAgentPane(paneInfo, labels = {}) {
  const program = paneInfo?.program;
  if (program?.shell) return Boolean(paneInfo.status && paneInfo.app);
  const name = labels["ork.name"];
  return Boolean(
    program?.agent ||
    paneInfo?.status ||
    (typeof name === "string" && name.trim()) ||
    labels["ork.session"] ||
    labels["ork.run"],
  );
}

export function resolvePaneStatus(paneStatus, labelState) {
  if (["error", "blocked"].includes(paneStatus) || ["asking", "blocked"].includes(labelState)) {
    return "blocked";
  }
  if (paneStatus === "done" || paneStatus === "working") return paneStatus;
  // The check of a worker that waits in the gate is part of its work.
  if (labelState === "working" || labelState === "waiting") return "working";
  if (paneStatus) return paneStatus;
  if (labelState === "idle" || labelState === "interrupted") return "idle";
  return "";
}
