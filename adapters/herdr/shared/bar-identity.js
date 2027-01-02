// A hook can lag an idle picker or report just the model executing an orchestrated turn.
// Match only the CLI's footer. Keep neither screen text nor a global preference.
import { checking, terminalRows, window } from "herdr";
import { canonicalHarness, HARNESS_LABELS, parseAgentIdentity, shownEffort } from "./identity.js";
import { formatTerminalRows } from "./inbox.js";

const AGY = /(?:^| {2,})(?:auto|default|request review|plan|accept[ -]edits) · (.+)$/iu;
const ENGINE = /^(Gemini (?:Carbon|Neon|Hydrogen|Helium|Argon)|Claude (?:Sonnet|Opus|Haiku) \d\.\d)$/iu;
const GPT = /^ *(GPT-\d+(?:\.\d+)?(?:[ -](?:Astra|Codex|Mini|Spark))*) (\w+) · /iu;
const LEVEL = /^(none|minimal|low|medium|high|xhigh|max|ultra|persistent)$/iu;

function footer(terminal, harness) {
  try {
    const total = terminalRows(terminal, 0, 0)?.total;
    if (!total) return null;
    const count = Math.min(total, harness === "codex" ? 4 : 1);
    const lines = formatTerminalRows(terminalRows(terminal, total - count, count));
    if (harness === "codex") {
      for (const line of lines.reverse()) {
        const match = GPT.exec(line);
        if (match && LEVEL.test(match[2])) return { model: match[1], effort: match[2] };
      }
      return null;
    }
    const fields = AGY.exec(lines.at(-1) || "")?.[1].split(" · ");
    if (!fields) return null;
    const orchestrated = /^Orchestrator$/iu.test(fields[0]);
    if (orchestrated) fields.shift();
    const model = ENGINE.test(fields[0]) ? fields[0] : "";
    const effort = model && LEVEL.test(fields[1]) ? fields[1] : "";
    return model || orchestrated ? { model, effort, orchestrated } : null;
  } catch {
    return null; // Detached during a tab or terminal switch.
  }
}

export function stopBar(view) {
  view.barWatch?.timer.cancel();
  view.barWatch = null;
}

function watch(view, cx, terminal, harness, session) {
  const key = JSON.stringify([terminal, harness, session]);
  if (view.barWatch?.key !== key) stopBar(view);
  if (!terminal || !["antigravity", "codex"].includes(harness) || checking()) return null;
  if (!view.barWatch) {
    const sample = () => footer(terminal, harness);
    const state = { key, value: sample() };
    state.timer = cx.timer.every(800, (tick) => {
      if (window()?.visible === false || view.barWatch !== state) return;
      const next = sample();
      if (JSON.stringify(next) === JSON.stringify(state.value)) return;
      state.value = next;
      tick.notify();
    });
    view.barWatch = state;
  }
  return view.barWatch.value;
}

export function barIdentity(view, cx, pane, field, peer, name) {
  const program = canonicalHarness(pane.program?.key);
  const label = canonicalHarness(field("harness") || peer?.harness);
  const harness = Object.hasOwn(HARNESS_LABELS, program) ? program : label || program;
  const changed = label && harness !== label;
  const live = watch(view, cx, pane.terminal, harness, field("session"));
  const rawModel = changed ? "" : field("model") || peer?.model || "";
  const same = !changed && (!peer?.model || peer.model === rawModel);
  const effort = changed ? "" : shownEffort(field("effort"), same ? peer : null);
  const identity = live?.model
    ? parseAgentIdentity("", live.model, live.effort)
    : parseAgentIdentity(changed ? "" : name, rawModel, effort);
  if (live?.orchestrated || /^Orchestrator(?: · |$)/iu.test(identity.modelShort)) {
    const engine = identity.modelShort.replace(/^(?:Gemini |gemini-(?:4-)?)/iu, "");
    identity.modelShort = engine && !/^Orchestrator/iu.test(engine) ? "Orch · " + engine : engine || "Orchestrator";
    identity.orchestrated = true;
    identity.description = identity.modelShort.replace(/^Orch · /u, "Orchestrator · ");
  }
  return { identity, harness, rawModel };
}
