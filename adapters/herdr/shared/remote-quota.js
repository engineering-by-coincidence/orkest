// A remote terminal's own label wins. On missing or stale labels, ask its source for just those windows.
import { checking, exec, window } from "herdr";
import { canonicalHarness } from "./identity.js";
import { remoteUsage, terminalUsage } from "./quota-live.js";

const read = 'bin="$HOME/.local/bin/ork"; [ -x "$bin" ] || bin=ork; exec "$bin" "$@"';
const unavailable = "Check the connection and update Orkest on the source machine.";
const missing = "No cached windows for this session. After a restart, the next prompt registers its account.";

export function stopPaneQuota(view) {
  view.remoteQuota?.timer.cancel();
  view.remoteQuota = null;
}

export function readPaneQuota(view, cx, telemetry, address, term, harness, model) {
  const original = terminalUsage(telemetry, address, term, harness, model);
  const labels = term?.labels || {};
  const session = labels["ork.session"];
  const source = /^([\w][\w.-]*)\/t[\da-z]+$/u.exec(address)?.[1];
  const app = canonicalHarness(labels["ork.harness"] || harness);
  const eligible = source && term?.address === address && (!term.machine || term.machine === source)
    && term.state === "live" && !labels["ork.run"] && typeof session === "string" && /^[\w.-]{1,128}$/u.test(session)
    && ["codex", "claude-code", "antigravity", "kiro"].includes(app)
    && (!original?.windows?.length || original.stale);
  const key = eligible && JSON.stringify([address, term.created_ms, session, app, labels["ork.model"], labels["ork.quota"]]);
  if (view.remoteQuota && view.remoteQuota.key !== key) stopPaneQuota(view);
  if (!key || !cx || checking()) return original;

  if ((!view.remoteQuota || view.remoteQuota.due) && window()?.visible) {
    const job = { key, raw: view.remoteQuota?.raw };
    view.remoteQuota = job;
    job.timer = cx.timer.after(60_000, (timerCx) => {
      job.due = true;
      if (view.remoteQuota === job) timerCx.notify();
    });
    cx.spawn(async (ctx) => {
      const args = ["-c", read, "ork", "quota", "--label", "--harness", app, "--session", session];
      const response = await exec("/bin/sh", args, { on: source, timeout: 5000 }).catch(() => null);
      if (view.remoteQuota !== job) return;
      if (response?.code === 0 && typeof response.stdout === "string" && response.stdout.length <= 4097) {
        job.raw = response.stdout.trim();
        if (job.raw === "null") job.hint = missing;
      } else job.hint = unavailable;
      ctx.notify();
    });
  }
  const job = view.remoteQuota;
  if (job?.raw === "null" && !original?.windows?.length) return { label: "Remote · pending", hint: missing };
  if (!job?.raw || job.raw === "null") return job?.hint ? { ...original, hint: job.hint } : original;
  const recovered = remoteUsage({ ...labels, "ork.quota": job.raw });
  if (!recovered.remoteSnapshot) return original;
  const prior = original.remoteSnapshot;
  return prior?.readSec >= recovered.remoteSnapshot.readSec ? original : recovered;
}
