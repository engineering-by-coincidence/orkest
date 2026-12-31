// What a worker of `ork run` says about itself on the labels of its own terminal.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

import { cleanText } from "./identity.js";

// Its check waits in the gate. That is part of its work, unlike a session that waits for someone.
export const isWaiting = (labels) => Boolean(labels?.["ork.run"]) && labels["ork.state"] === "waiting";

export const labelState = (labels) => (isWaiting(labels) ? "working" : labels?.["ork.state"]);

export const workerUpdate = (labels) => (labels?.["ork.run"] ? cleanText(labels["ork.update"], 100) : "");

// Workers that need someone and are not in a list of agents, because Herdr knows no status of them.
export function countBlockedWorkers(terminals, listed) {
  const known = new Set(listed.map((agent) => agent.address));
  return terminals.filter(({ address, state, labels }) =>
    state === "live" && labels?.["ork.run"] && labels["ork.state"] === "blocked" && !known.has(address)).length;
}
