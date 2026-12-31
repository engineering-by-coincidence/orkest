// Pure agent identity, Martian color, timestamp, link, and harness CLI helpers.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

export const HARNESS_LABELS = Object.freeze({
  agy: "Agy",
  antigravity: "Agy",
  claude: "Claude",
  "claude-code": "Claude",
  codex: "Codex",
  gemini: "Agy",
  kiro: "Kiro",
  "kiro-cli": "Kiro",
  opencode: "OpenCode",
  openrouter: "OpenRouter",
});

export const HARNESS_ICONS = Object.freeze({
  agy: { icon: "icons/antigravity.svg", tint: false },
  antigravity: { icon: "icons/antigravity.svg", tint: false },
  claude: { icon: "icons/claude.svg", tint: false },
  "claude-code": { icon: "icons/claude.svg", tint: false },
  codex: { icon: "icons/codex.svg", tint: false },
  gemini: { icon: "icons/antigravity.svg", tint: false },
  kiro: { icon: "icons/kiro.svg", tint: false },
  "kiro-cli": { icon: "icons/kiro.svg", tint: false },
  opencode: { icon: "icons/opencode.svg", tint: true },
  openrouter: { icon: "icons/opencode.svg", tint: true },
});

export const MARTIAN_COLOR_KEYS = Object.freeze([
  "ansi6",
  "ansi2",
  "ansi3",
  "ansi4",
  "ansi5",
  "ansi1",
]);

const EFFORT_NAMES = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
export const EFFORT_LEVELS = Object.freeze(Object.fromEntries(
  EFFORT_NAMES.map((label, level) => [label, { label, level }]),
));
const EFFORT_SUFFIX = new RegExp(`(?:[\\s([\\-])(${EFFORT_NAMES.join("|")}|med)[)\\]]?\\s*$`, "iu");

export const LAUNCH_HARNESSES = Object.freeze([
  Object.freeze({
    id: "claude-code",
    label: "Claude Code",
    // With any `--settings`, it reports its status to Herdr even if its own settings turn titles off.
    argv: Object.freeze(["claude", "--settings", "{}"]),
    takesModel: true,
    takesEffort: true,
    takesPrompt: true,
    efforts: Object.freeze(["low", "medium", "high", "xhigh", "max"]),
  }),
  Object.freeze({
    id: "codex",
    label: "Codex",
    argv: Object.freeze(["codex", "--no-daemon"]),
    takesModel: true,
    takesEffort: true,
    takesPrompt: true,
    efforts: Object.freeze(EFFORT_NAMES.slice(1)),
  }),
  Object.freeze({
    id: "antigravity",
    label: "Antigravity",
    argv: Object.freeze(["agy"]),
    takesModel: true,
    takesEffort: true,
    takesPrompt: true,
    efforts: Object.freeze(["low", "medium", "high", "xhigh"]),
  }),
  Object.freeze({
    id: "opencode",
    label: "OpenCode",
    argv: Object.freeze(["opencode"]),
    takesModel: true,
    takesEffort: false,
    takesPrompt: true,
    efforts: Object.freeze([]),
  }),
  Object.freeze({
    id: "kiro",
    label: "Kiro",
    argv: Object.freeze(["kiro-cli"]),
    takesModel: true,
    takesEffort: true,
    takesPrompt: false,
    efforts: Object.freeze(["low", "medium", "high", "xhigh", "max"]),
  }),
]);

export function cleanText(value, limit = 140) {
  if (typeof value !== "string") return "";
  const compact = value.replaceAll(/\s+/gu, " ").trim();
  if (compact.length <= limit) return compact;
  return `${compact.slice(0, Math.max(1, limit - 1))}…`;
}

export function canonicalHarness(raw) {
  const key = cleanText(String(raw || ""), 32).toLowerCase();
  if (key === "claude" || key === "claude-code") return "claude-code";
  if (key === "codex") return "codex";
  if (key === "agy" || key === "antigravity" || key === "gemini") return "antigravity";
  if (key === "opencode") return "opencode";
  if (key === "kiro" || key === "kiro-cli") return "kiro";
  if (key === "openrouter") return "openrouter";
  return key;
}

export function harnessLaunchSpec(harness) {
  const key = canonicalHarness(harness);
  return LAUNCH_HARNESSES.find((spec) => spec.id === key) || LAUNCH_HARNESSES[0];
}

export function buildLaunchArgv(harness, { model = "", effort = "", prompt = "" } = {}) {
  const spec = harnessLaunchSpec(harness);
  const cleanModel = spec.takesModel ? String(model || "").trim() : "";
  const cleanEffort = spec.takesEffort ? String(effort || "").trim().toLowerCase() : "";
  const validEffort = cleanEffort && spec.efforts.includes(cleanEffort) ? cleanEffort : "";
  const cleanPrompt = spec.takesPrompt ? String(prompt || "").trim() : "";

  if (spec.id === "kiro") {
    if (!cleanModel && !validEffort) return ["kiro-cli"];
    return [
      "kiro-cli",
      "chat",
      ...(cleanModel ? ["--model", cleanModel] : []),
      ...(validEffort ? ["--effort", validEffort] : []),
    ];
  }

  const args = [...spec.argv];
  if (cleanModel) args.push("--model", cleanModel);
  if (validEffort) {
    if (spec.id === "codex") {
      args.push("-c", `model_reasoning_effort="${validEffort}"`);
    } else {
      args.push("--effort", validEffort);
    }
  }
  if (cleanPrompt) {
    if (spec.id === "antigravity") {
      args.push("--prompt-interactive", cleanPrompt);
    } else if (spec.id === "opencode") {
      args.push("--prompt", cleanPrompt);
    } else if (cleanPrompt.startsWith("-")) {
      args.push("--", cleanPrompt);
    } else {
      args.push(cleanPrompt);
    }
  }
  return args;
}

export function harnessLabel(harness) {
  const key = cleanText(String(harness || ""), 32).toLowerCase();
  return HARNESS_LABELS[key] || (key ? key[0].toUpperCase() + key.slice(1) : "Agent");
}

export function harnessIconSpec(harness, liveProgram = null) {
  if (liveProgram?.icon === HARNESS_ICONS.claude.icon) return HARNESS_ICONS.claude;
  if (liveProgram?.icon) {
    return { icon: String(liveProgram.icon), tint: Boolean(liveProgram.tint) };
  }
  const key = cleanText(String(harness || ""), 32).toLowerCase();
  return HARNESS_ICONS[key] || { icon: "icons/agent.svg", tint: true };
}

export function isRedundantHarnessBadge(shortName, harness) {
  const left = cleanText(shortName, 60).toLowerCase();
  const right = cleanText(harness, 32).toLowerCase();
  if (!left || !right || left === right || left.startsWith(right) || right.startsWith(left)) {
    return true;
  }
  return right === "agy" && left.startsWith("antigravity");
}

export function repoBasename(cwd) {
  if (typeof cwd !== "string" || !cwd.trim()) return "";
  // Orkest uses the shared Git directory as the project identity, including for linked worktrees.
  const trimmed = cwd.replace(/\/+$/u, "").replace(/\/\.git$/u, "");
  return trimmed.split("/").at(-1) || trimmed;
}

export function formatFolderPath(cwd, homeDir = "") {
  if (!cwd) return "";
  if (homeDir && cwd === homeDir) return "~";
  if (homeDir && cwd.startsWith(`${homeDir}/`)) return `~${cwd.slice(homeDir.length)}`;
  return cwd;
}

export function isRemoteTerminal(target) {
  if (!target || typeof target !== "object") return false;
  return Boolean(target.machine || String(target.terminal ?? target.address ?? "").includes("/"));
}

export function shortMartianName(fullName, fallback = "agent", modelFallback = "") {
  const clean = cleanText(fullName, 120);
  if (!clean) return fallback;
  if (/^run\s+\d+$/iu.test(clean)) return clean;
  if (clean === "run" || clean.startsWith("run-")) {
    const hint = cleanText(modelFallback, 120);
    if (hint) {
      const lastSegment = hint.split("·").at(-1)?.trim() || hint;
      const tail = lastSegment.split("/").at(-1) || "";
      const shortModel = tail.replace(/-\d{4,}$/u, "");
      if (shortModel && shortModel !== "run") return shortModel;
    }
    return fallback !== "agent" && !/^t\d+$/u.test(fallback) ? fallback : "worker";
  }
  const first = clean.split("-", 1)[0];
  return first || clean;
}

export function martianColorKey(name) {
  const short = shortMartianName(name, "agent").toLowerCase();
  let hash = 2_166_136_261;
  for (const ch of short) {
    hash ^= ch.codePointAt(0) || 0;
    hash = Math.imul(hash, 16_777_619);
  }
  return MARTIAN_COLOR_KEYS[(hash >>> 0) % MARTIAN_COLOR_KEYS.length];
}

export function botIconForStatus(status) {
  if (status === "blocked") return "mods/ork/bot-alert.svg";
  if (status === "working") return "mods/ork/bot-working.svg";
  return "mods/ork/bot-idle.svg";
}

export function compactModelLabel(rawModel) {
  const text = cleanText(rawModel, 60).split("/").at(-1) || "";
  if (!text) return "";
  return text
    .replace(/^claude-/iu, "")
    .replace(/-\d{8}$/u, "")
    .replace(EFFORT_SUFFIX, "").trim();
}

// The label is newer than the last `ork status`, except when its user has chosen a level since the last
// event. Then the label still shows what was on file.
export function shownEffort(label, peer) {
  const onFile = peer?.effort || "";
  const shown = label || onFile;
  return shown === onFile && peer?.chosenEffort ? peer.chosenEffort : shown;
}

export function parseAgentIdentity(fullName, rawModel = "", rawEffort = "") {
  const cleanFull = cleanText(fullName, 120);
  let model = cleanText(rawModel, 80);
  const shortName = shortMartianName(cleanFull, "agent", model);
  let effortKey = cleanText(rawEffort, 20).toLowerCase();

  if (model) {
    const suffixMatch = EFFORT_SUFFIX.exec(model);
    if (suffixMatch) {
      effortKey ||= suffixMatch[1].toLowerCase();
      model = model.slice(0, suffixMatch.index).trim();
    }
  }

  const parts = cleanFull.split("-");
  const tailHex = parts.at(-1) || "";
  const isMartian = parts.length >= 3 && /^[0-9a-f]{2}$/iu.test(tailHex);
  if (parts.length >= 4 && isMartian) {
    const effortIdx = parts.findLastIndex(
      (part, idx) =>
        idx > 0 && idx < parts.length - 1 && Object.hasOwn(EFFORT_LEVELS, part.toLowerCase()),
    );
    if (effortIdx > 0) {
      if (!effortKey) effortKey = parts[effortIdx].toLowerCase();
      if (!model && effortIdx > 1) {
        model = parts.slice(1, effortIdx).join("-");
      }
    }
  }

  if (effortKey === "med") effortKey = "medium";
  const effortInfo = Object.hasOwn(EFFORT_LEVELS, effortKey)
    ? EFFORT_LEVELS[effortKey] : { label: effortKey, level: 0 };
  return {
    shortName,
    isMartian,
    modelShort: compactModelLabel(model),
    effortLabel: effortInfo.label,
    effortLevel: effortInfo.level,
  };
}

export function hasAskingQuestion(asking) {
  if (asking === true) return true;
  if (!asking || typeof asking !== "object" || Array.isArray(asking)) return false;
  return Object.keys(asking).length > 0;
}

export function normalizeStatus(rawStatus, asking = null) {
  if (hasAskingQuestion(asking)) return "blocked";
  const statusWord = rawStatus && typeof rawStatus === "object" ? rawStatus.state : rawStatus;
  const lower = cleanText(String(statusWord || ""), 32).toLowerCase();
  if (["asking", "blocked", "error", "failed", "waiting", "needs_input"].includes(lower)) {
    return "blocked";
  }
  if (["working", "running", "busy", "active"].includes(lower)) {
    return "working";
  }
  if (["done", "complete", "completed", "accepted", "supported", "finished"].includes(lower)) {
    return "done";
  }
  return "idle";
}

export function statusColorKey(status) {
  if (status === "blocked") return "blocked";
  if (status === "working") return "working";
  if (status === "done") return "done";
  return "idle";
}

export function statusLabel(status) {
  if (status === "blocked") return "Needs attention";
  if (status === "working") return "Working";
  if (status === "done") return "Done";
  return "Idle";
}

export function secToMs(seconds) {
  return typeof seconds === "number" && Number.isFinite(seconds) && seconds > 0
    ? seconds * 1000
    : null;
}

export function parseAgentTimestamp(value) {
  if (typeof value === "number") return Number.isFinite(value) && value > 0 ? value : null;
  if (typeof value !== "string" || !value.trim()) return null;
  const text = value.trim();
  if (/^\d+(?:\.\d+)?$/u.test(text)) {
    const numeric = Number(text);
    return Number.isFinite(numeric) && numeric > 0 ? numeric : null;
  }
  const parsed = Date.parse(text);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : null;
}

export function agentLifetimeSince(row) {
  const candidates = [
    row?.startedAt,
    secToMs(row?.started),
    row?.startedAtMs,
    row?.started_ms,
    row?.createdAt,
    row?.start_ms,
  ];
  for (const candidate of candidates) {
    const parsed = parseAgentTimestamp(candidate);
    if (parsed !== null) return parsed;
  }
  return null;
}

export function formatRelativeAge(timestampMs, nowMs = Date.now()) {
  if (!Number.isFinite(timestampMs) || timestampMs <= 0) return "";
  const seconds = Math.max(0, Math.floor((nowMs - timestampMs) / 1000));
  if (seconds < 60) return "now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h`;
  return `${Math.floor(seconds / 86_400)}d`;
}

export function formatResetCountdown(isoOrMs, nowMs = Date.now()) {
  let target = NaN;
  if (typeof isoOrMs === "number") target = isoOrMs;
  else if (typeof isoOrMs === "string") target = Date.parse(isoOrMs);
  if (!Number.isFinite(target)) return "";
  const remainingSec = Math.max(0, Math.floor((target - nowMs) / 1000));
  if (remainingSec < 60) return "<1m";
  const hours = Math.floor(remainingSec / 3600);
  const minutes = Math.floor((remainingSec % 3600) / 60);
  if (hours >= 24) {
    const days = Math.floor(hours / 24);
    const remHours = hours % 24;
    return remHours > 0 ? `${days}d ${remHours}h` : `${days}d`;
  }
  if (hours > 0) return minutes > 0 ? `${hours}h ${minutes}m` : `${hours}h`;
  return `${minutes}m`;
}

export function agentAge(row, now = Date.now()) {
  const statusSince = parseAgentTimestamp(row?.since);
  const lifetimeSince = agentLifetimeSince(row);
  const elapsed = formatRelativeAge(statusSince, now);
  const statusAge = elapsed === "now" ? "<1m" : elapsed;
  const lifetimeAge = formatRelativeAge(lifetimeSince, now);
  const stateName = statusLabel(row?.status);
  const statusDetail = statusAge ? `${stateName} for ${statusAge}` : "";
  const lifetimeDetail = lifetimeAge ? `Lifetime ${lifetimeAge}` : "";
  return {
    statusAge,
    lifetimeAge,
    statusDetail,
    lifetimeDetail,
    detail: [statusDetail, lifetimeDetail].filter(Boolean).join(" · "),
    compactIdle: row?.status === "idle" && statusAge ? `idle ${statusAge}` : "",
  };
}

export function cleanTerminalTaskTitle(rawTitle, cwd = "", branch = "") {
  let text = typeof rawTitle === "string" ? rawTitle.replaceAll(/\s+/gu, " ").trim() : "";
  text = text
    .replace(/\s*\|\s*[0-9a-f]{6,}[0-9a-f-….]*$/iu, "")
    .replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}~/]+/u, "")
    .trim();
  const isShellPromptTitle = /^[^/\s]+@[^:\s]+:/u.test(text) || /^t\d+$/u.test(text);
  if (!text || isShellPromptTitle) {
    const repo = repoBasename(cwd);
    return [repo, branch].filter(Boolean).join(" · ");
  }
  return cleanText(text, 240);
}

export function taskLinks(focusText = "") {
  const links = [];
  for (const match of String(focusText || "").matchAll(
    /https:\/\/[\w.-]+(?::\d+)?\/(?:[\w.~-]+\/)*(pull|merge_requests|browse)\/(\d+|[A-Z][A-Z0-9_]*-\d+)(?=$|[\s),.;!?#/\]])/gu,
  )) {
    const [url, kind, id] = match;
    const isTicket = kind === "browse";
    if (isTicket !== id.includes("-") || links.some((link) => link.url === url)) continue;
    const prefix = { pull: "PR #", merge_requests: "MR !", browse: "" }[kind];
    links.push({ url, label: prefix + id });
  }
  return links;
}

export function taskCaption(task, links) {
  if (!links || links.length === 0) return task;
  const words = String(task || "")
    .split(/\s+/u)
    .filter((word) => links.every((link) => link.url !== word));
  return words.join(" ") || task;
}

export function contrastInk(rgb) {
  const toLinear = (channel) => {
    const srgb = channel / 255;
    return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
  };
  const light = 0.2126 * toLinear(rgb[0]) + 0.7152 * toLinear(rgb[1]) + 0.0722 * toLinear(rgb[2]);
  return (light + 0.05) / 0.05 >= 1.05 / (light + 0.05) ? 0 : 255;
}

export function channels(background) {
  return [1, 3, 5].map((idx) => Number.parseInt(background.slice(idx, idx + 2), 16));
}

export function inkOn(hex) {
  return contrastInk(channels(hex)) === 0 ? "#000000" : "#ffffff";
}

export function mixColors(background, foreground, weight) {
  return (
    "#" +
    [1, 3, 5]
      .map((idx) => {
        const base = Number.parseInt(background.slice(idx, idx + 2), 16);
        const ink = Number.parseInt(foreground.slice(idx, idx + 2), 16);
        return Math.round(base + (ink - base) * weight)
          .toString(16)
          .padStart(2, "0");
      })
      .join("")
  );
}

export function programInk(baseTheme, background) {
  const rgb = channels(background);
  const ink = contrastInk(rgb);
  const mix = (weight) =>
    "#" +
    rgb
      .map((channel) =>
        Math.round(channel + (ink - channel) * weight)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("");
  const foreground = mix(1);
  return {
    ...baseTheme,
    foreground,
    muted: foreground,
    dim: mix(0.78),
    hover: mix(0.12),
    accent: foreground,
    working: foreground,
    blocked: foreground,
    done: foreground,
  };
}
