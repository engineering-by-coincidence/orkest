// Describe the launch, never the contents of a terminal, command string or environment.
const commands = new Map([
  ["gh run watch", "Watch GitHub Actions"], ["gh pr checks", "Check pull request"],
  ["cargo xtask test", "Run project tests"], ["cargo xtask check", "Check project"],
  ["cargo test", "Run Rust tests"], ["cargo build", "Build Rust project"], ["cargo check", "Check Rust code"],
  ["node --test", "Run Node tests"], ["npm test", "Run tests"], ["npm run build", "Build project"],
  ["git fetch", "Fetch Git updates"], ["git status", "Check Git status"],
]);

function words(value) {
  if (typeof value !== "string" || !/^[a-z][a-z0-9_-]{0,48}$/iu.test(value)) return "";
  const action = /^(cache|data|files|db|logs|index|assets)[_-]?(copy|verify|check|sync|backup)$/iu.exec(value);
  if (action) value = action[2] + "-" + action[1];
  const text = value.replace(/([a-z])([A-Z])/gu, "$1 $2").replace(/[-_]+/gu, " ").trim();
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function scriptTask(file) {
  if (!file || file.startsWith("-")) return "";
  const stem = file?.split("/").at(-1)?.match(/^([a-z][\w-]*)\.(?:sh|bash|py|m?js|ts)$/iu)?.[1];
  if (!stem) return "";
  if (/^integrat(?:ed|ion)[-_]checks?$/iu.test(stem)) return "Run integration checks";
  const after = /^(.+)[-_]after$/iu.exec(stem);
  return after ? words("run-" + after[1]) : words(stem);
}

function commandTask(args) {
  if (!Array.isArray(args) || !args.every((arg) => typeof arg === "string")) return "";
  let i = 0;
  while (i < args.length) {
    const bin = args[i++].split("/").at(-1);
    const first = args[i];
    if (bin === "nice" || bin === "ionice") {
      while (/^-[nc](?:-?\d+)?$/u.test(args[i])) {
        if (args[i].length === 2 && !/^-?\d+$/u.test(args[++i])) return "";
        i++;
      }
      if (args[i] === "--") i++;
      continue;
    }
    if (bin === "ork" && first === "gate" && args.includes("--", i)) {
      i = args.indexOf("--", i) + 1;
      continue;
    }
    if (first === "run" && /(?:^|-)recovery$/u.test(bin)) return "Run recovery";
    const key = bin + " " + first;
    const script = /^(?:(?:ba|z)?sh|python3?|node)$/u.test(bin) ? first : bin;
    return commands.get(key + " " + args[i + 1]) || commands.get(key) || scriptTask(script);
  }
  return "";
}

export function backgroundTask(term) {
  return commandTask(term.argv) || words(term.name || term.template || "") || term.program?.name || "Background task";
}
