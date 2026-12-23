// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
// Git worktree, space location, and core machine lookup helpers for `ork-amp-side`.

import { exec, hc } from "herdr";

export function place(s, ps) {
  const tabs = new Set((s.tabs ?? []).map((c) => c.id));
  return ps.find((p) => tabs.has(p.tab) && p.cwd)?.cwd || s.folder;
}

export function spaceLocations(sp, ps) {
  const spaceByTab = new Map();
  const cwdBySpace = new Map();
  for (const s of sp) for (const tab of s.tabs ?? []) spaceByTab.set(tab.id, s.id);
  for (const pane of ps) {
    const id = spaceByTab.get(pane.tab);
    if (id && pane.cwd && !cwdBySpace.has(id)) cwdBySpace.set(id, pane.cwd);
  }
  const locations = sp.map((s) => {
    const machine = s.machine ?? null;
    const cwd = cwdBySpace.get(s.id) ?? s.folder;
    return { machine, cwd, key: JSON.stringify([machine, cwd]) };
  });
  return { spaceByTab, locations };
}

const base = (path) => path.replace(/\/+$/u, "").split("/").pop();
const repoName = (common) => {
  if (common.endsWith("/.git")) return base(common.slice(0, -5));
  const own = base(common);
  return own === ".bare" ? base(common.slice(0, -own.length - 1)) : own.replace(/\.git$/u, "");
};

async function both(a, b) {
  const done = await Promise.allSettled([a, b]);
  const failed = done.find((d) => d.status === "rejected");
  if (failed) throw failed.reason;
  return done.map((d) => d.value);
}

export async function coreMachines() {
  const result = await hc(["machine", "ls", "--json"]);
  return result.code === 0
    ? (JSON.parse(result.stdout).machines ?? []).filter((m) => !m.temporary)
    : null;
}

export async function inspectSpaceGit(list, key, cx) {
  const [on, cwd] = JSON.parse(key);
  list.checked[key] = Date.now();
  list.unsure.delete(key);
  try {
    const [r, common] = await both(
      exec("git", ["rev-parse", "--path-format=absolute", "--show-toplevel"], { cwd, on }),
      exec("git", ["rev-parse", "--path-format=absolute", "--git-common-dir"], { cwd, on }),
    );
    if (r.code !== 0 || common.code !== 0) {
      if (!/not a git repository/iu.test(r.code !== 0 ? r.stderr : common.stderr)) {
        list.unsure.add(key);
        list.git[key] ??= null;
      } else list.git[key] = null;
      return;
    }
    const top = r.stdout.replace(/\n$/u, "");
    const repo = common.stdout.replace(/\n$/u, "");
    const [branch, counts] = await both(
      exec("git", ["symbolic-ref", "-q", "HEAD"], { cwd, on }),
      exec("git", ["rev-list", "--left-right", "--count", "HEAD...@{upstream}"], { cwd, on }),
    );
    const name = repoName(repo);
    const [ahead, behind] =
      counts.code === 0 ? counts.stdout.trim().split(/\s+/u).map(Number) : [0, 0];
    const info = {
      name,
      branch:
        branch.code === 0 ? branch.stdout.trim().replace(/^refs\/heads\//u, "") : "(detached)",
      ahead,
      behind,
      repo: JSON.stringify([on, repo]),
      linked: repo !== `${top}/.git`,
    };
    list.git[key] = info;
    if (!on) list.watch(repo, cx);
  } catch {
    list.git[key] ??= null;
    list.unsure.add(key);
  }
}
