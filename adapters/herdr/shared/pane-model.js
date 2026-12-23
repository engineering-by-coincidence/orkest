// Pure pane context, shell-child restoration, agent-pane detection, and status priority helpers.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

// Herdr exposes `shown` only for the focused pane. Other panes still report the
// displayed app alongside the underlying shell's terminal and program.
function restoredChild(source, host, list) {
  const session = host?.labels?.["ork.session"];
  if (!source?.program?.shell || !source.app || !session) return null;
  const matches = list.filter(
    (term) =>
      term.parent === source.terminal &&
      term.state === "live" &&
      term.labels?.["ork.session"] === session &&
      (!term.report?.app || term.report.app === source.app),
  );
  return matches.length === 1 ? matches[0] : null;
}

// A replacement belongs only to its host pane. A floating peek has no pane.
export function paneContext(source, focus, list) {
  const host = source?.terminal ? list.find((item) => item.address === source.terminal) : null;
  let liveTerm;
  if (source && focus?.pane === source.pane) {
    if (focus.shown && focus.shown !== source.terminal) {
      liveTerm = list.find((item) => item.address === focus.shown);
    }
  } else {
    liveTerm = restoredChild(source, host, list);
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
  if (program?.shell) return false;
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
  if (paneStatus === "error" || paneStatus === "blocked" || labelState === "asking") {
    return "blocked";
  }
  if (paneStatus === "done" || paneStatus === "working") return paneStatus;
  if (labelState === "working") return "working";
  if (paneStatus) return paneStatus;
  if (labelState === "idle" || labelState === "interrupted") return "idle";
  return "";
}
