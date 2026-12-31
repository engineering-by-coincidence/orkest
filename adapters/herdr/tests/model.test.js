// Pure unit tests for `adapters/herdr/shared/{identity,model,subagents,inbox}.js`.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  buildLaunchArgv,
  cleanTerminalTaskTitle,
  harnessIconSpec,
  martianColorKey,
  parseAgentIdentity,
  taskCaption,
  taskLinks,
} from "../shared/identity.js";
import { sharedCheckouts } from "../shared/inbox.js";
import {
  agentDetails,
  agentDirectory,
  agentReport,
  attentionInbox,
  buildTelemetrySnapshot,
  destination,
  detectNotificationTransitions,
  extractSessionsFromStatus,
  formatTerminalRows,
  groupInbox,
  subAgentsOf,
} from "../shared/model.js";

describe("identity and direct harness launch arguments", () => {
  it("routes mode destinations to agents and usage", () => {
    assert.equal(destination("usage"), "usage");
    assert.equal(destination("quota"), "usage");
    assert.equal(destination("agents"), "agents");
    assert.equal(destination("peers"), "agents");
    assert.equal(destination(""), "agents");
  });

  it("builds direct CLI argv for each harness only with flags its CLI accepts", () => {
    assert.deepEqual(
      buildLaunchArgv("claude-code", { model: "claude-sonnet-4-6", effort: "high", prompt: "Fix bug" }),
      ["claude", "--settings", "{}", "--model", "claude-sonnet-4-6", "--effort", "high", "Fix bug"],
    );
    assert.deepEqual(
      buildLaunchArgv("claude", { prompt: "-check flags" }),
      ["claude", "--settings", "{}", "--", "-check flags"],
    );
    assert.deepEqual(
      buildLaunchArgv("codex", { model: "gpt-6-sol", effort: "xhigh", prompt: "Audit tests" }),
      ["codex", "--no-daemon", "--model", "gpt-6-sol", "-c", 'model_reasoning_effort="xhigh"', "Audit tests"],
    );
    assert.deepEqual(
      buildLaunchArgv("antigravity", { model: "gemini-3.8-flash-high", effort: "medium", prompt: "Inspect UI" }),
      ["agy", "--model", "gemini-3.8-flash-high", "--effort", "medium", "--prompt-interactive", "Inspect UI"],
    );
    assert.deepEqual(
      buildLaunchArgv("opencode", { model: "openrouter/z-ai/glm-5.3-flash", effort: "high", prompt: "Summarize" }),
      ["opencode", "--model", "openrouter/z-ai/glm-5.3-flash", "--prompt", "Summarize"],
    );
    assert.deepEqual(buildLaunchArgv("kiro", {}), ["kiro-cli"]);
    assert.deepEqual(
      buildLaunchArgv("kiro-cli", { model: "claude-haiku-5.5", effort: "low", prompt: "Ignored prompt" }),
      ["kiro-cli", "chat", "--model", "claude-haiku-5.5", "--effort", "low"],
    );
  });

  it("parses Martian names, effort suffixes, task links, and Claude untinted icon", () => {
    const parsed = parseAgentIdentity("phobos-claude-opus-4-6-high-a1", "", "");
    assert.equal(parsed.shortName, "phobos");
    assert.equal(parsed.isMartian, true);
    assert.equal(parsed.modelShort, "opus-4-6");
    assert.equal(parsed.effortLabel, "high");
    assert.equal(parsed.effortLevel, 4);
    assert.match(martianColorKey("phobos-a1"), /^ansi[1-6]$/u);

    const claudeIcon = harnessIconSpec("claude-code", { icon: "icons/claude.svg", tint: true });
    assert.deepEqual(claudeIcon, { icon: "icons/claude.svg", tint: false });

    const focus = "Review https://github.com/org/repo/pull/42 and https://jira.example.com/browse/CORE-99 now";
    const links = taskLinks(focus);
    assert.deepEqual(links, [
      { url: "https://github.com/org/repo/pull/42", label: "PR #42" },
      { url: "https://jira.example.com/browse/CORE-99", label: "CORE-99" },
    ]);
    assert.equal(taskCaption(focus, links), "Review and now");
    assert.equal(cleanTerminalTaskTitle("user@host:~/repo", "/work/ork", "feat/plugin"), "ork · feat/plugin");
  });
});

describe("ork status sessions, runs, and sub-agents", () => {
  it("converts Unix-second timestamps, handles missing account/branch, and maps asking + runs", () => {
    const entries = extractSessionsFromStatus({
      now: 1_700_000_100,
      sessions: [
        {
          name: "deimos-7f",
          harness: "claude-code",
          id: "11111111-2222-3333-4444-555555555555",
          model: "claude-sonnet-4-6",
          effort: "high",
          directory: "/work/repo",
          worktree: "/work/repo",
          project: "/work/repo",
          state: "working",
          since: 1_700_000_050,
          started: 1_700_000_000,
          asking: { main: 1_700_000_080 },
          agents: [{ id: "sub-1", kind: "Explore", since: 1_700_000_060 }],
          focus: "Checking status schema",
        },
      ],
      runs: [
        {
          id: 7,
          kind: "consult",
          harness: "codex",
          model: "gpt-6-sol",
          effort: "medium",
          directory: "/work/repo",
          caller: "deimos-7f",
          started: 1_700_000_070,
          seconds: null,
          failure: null,
        },
        {
          id: 8,
          kind: "run",
          harness: "antigravity",
          model: "gemini-3.8-flash-high",
          directory: "/work/repo",
          caller: "deimos-7f",
          started: 1_700_000_010,
          seconds: 25,
          failure: null,
        },
      ],
    });

    assert.equal(entries.length, 3);
    assert.equal(entries[0].status, "blocked");
    assert.equal(entries[0].since, 1_700_000_080_000);
    assert.equal(entries[0].startedAt, 1_700_000_000_000);
    assert.equal(entries[0].account, "");
    assert.equal(entries[0].branch, "");
    assert.equal(entries[1].kind, "run");
    assert.equal(entries[1].runId, 7);
    assert.equal(entries[1].status, "working");
    assert.equal(entries[1].focus, "a question from deimos-7f");
    assert.equal(entries[2].status, "done");
  });

  it("merges ork status agents[] with Herdr terminal records descriptions", () => {
    const subs = subAgentsOf(
      {
        id: "sess-1",
        state: "working",
        asking: { "a-2": 1_700_000_090 },
        agents: [
          { id: "a-1", kind: "Explore", since: 1_700_000_020 },
          { id: "a-2", kind: "Plan", since: 1_700_000_030 },
        ],
      },
      {
        records: {
          "a-1": { description: "Audit adapter line limits", model: "haiku" },
          "a-3": { kind: "Review", description: "Cold diff check", state: "working" },
        },
      },
    );

    assert.equal(subs.length, 3);
    assert.deepEqual(
      subs.map((s) => ({ id: s.id, kind: s.kind, task: s.task, status: s.status })),
      [
        { id: "a-1", kind: "Explore", task: "Audit adapter line limits", status: "working" },
        { id: "a-2", kind: "Plan", task: "", status: "blocked" },
        { id: "a-3", kind: "Review", task: "Cold diff check", status: "working" },
      ],
    );
  });
});

describe("agentDirectory, restored sessions, remote labels, and inbox", () => {
  it("keeps current space strict even when folders overlap", () => {
    const space = { id: "sp-1", folder: "/work/repo", tabs: [{ id: "tab-1" }] };
    const { rows } = agentDirectory({
      space,
      allSpaces: false,
      terminals: [
        {
          address: "t1",
          cwd: "/work/repo",
          program: { key: "claude", name: "Claude", agent: true },
          labels: { "ork.session": "s1", "ork.name": "ares-11", "herdr.space": "sp-1" },
        },
        {
          address: "t2",
          cwd: "/work/repo",
          program: { key: "codex", name: "Codex", agent: true },
          labels: { "ork.session": "s2", "ork.name": "eris-22", "herdr.space": "sp-2" },
        },
      ],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t1" }],
      agents: [],
      peers: [],
    });
    assert.deepEqual(rows.map((r) => r.terminal), ["t1"]);
  });

  it("promotes a resumed child with ork.session right away and inherits only identity", () => {
    const { rows } = agentDirectory({
      allSpaces: true,
      terminals: [
        {
          address: "t10",
          state: "live",
          cwd: "/work/repo",
          program: { key: "zsh", name: "zsh", shell: true, agent: false },
          labels: {
            "ork.session": "uuid-1",
            "ork.name": "phobos-a1",
            "ork.harness": "claude-code",
            "ork.model": "claude-opus-4-6",
            "ork.effort": "high",
            "ork.focus": "Old stale focus",
            "ork.quota": '{"read":100}',
          },
        },
        {
          address: "t11",
          parent: "t10",
          state: "live",
          cwd: "/work/repo",
          title: "Fresh resumed work",
          program: { key: "claude", name: "Claude Code", agent: true },
          status: "working",
          labels: { "ork.session": "uuid-1" },
        },
      ],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t10" }],
      agents: [],
      peers: [],
    });

    assert.equal(rows.length, 1);
    assert.equal(rows[0].terminal, "t11");
    assert.equal(rows[0].fullName, "phobos-a1");
    assert.equal(rows[0].modelShort, "opus-4-6");
    assert.equal(rows[0].effortLabel, "high");
    assert.equal(rows[0].task, "Fresh resumed work");
  });

  it("reads remote machine terminals and worker terminals from ork.* labels alone", () => {
    const { rows } = agentDirectory({
      allSpaces: true,
      terminals: [
        {
          address: "devbox/t4",
          machine: "devbox",
          state: "live",
          cwd: "/home/dev/app",
          program: { key: "codex", name: "Codex", agent: true },
          labels: {
            "ork.session": "rem-1",
            "ork.name": "titan-b2",
            "ork.harness": "codex",
            "ork.model": "gpt-6-astra",
            "ork.effort": "max",
            "ork.state": "asking",
            "ork.agents": "2",
            "ork.focus": "Remote deployment check",
          },
        },
        {
          address: "t9",
          parent: "t1",
          state: "live",
          cwd: "/work/app",
          program: { key: "agy", name: "Antigravity", agent: true },
          labels: {
            "ork.run": "12",
            "ork.harness": "antigravity",
            "ork.model": "gemini-3.8-flash-high",
            "ork.state": "working",
            "ork.focus": "Delegated check",
          },
        },
      ],
      panes: [],
      agents: [],
      peers: [],
    });

    assert.equal(rows.length, 2);
    const remote = rows.find((r) => r.terminal === "devbox/t4");
    assert.equal(remote.machine, "devbox");
    assert.equal(remote.status, "blocked");
    assert.deepEqual(agentDetails(remote), ["max effort", "2 sub-agents"]);

    const worker = rows.find((r) => r.terminal === "t9");
    assert.equal(worker.runId, 12);
    assert.equal(worker.fullName, "run 12");
  });

  it("shows an agent with a pane of its own once, before and after its session is known", () => {
    const run = {
      id: 4,
      kind: "run",
      harness: "codex",
      model: "gpt-6-sol",
      effort: "high",
      directory: "/work/app",
      caller: "ares-11",
      started: 1_700_000_050,
    };
    const session = {
      id: "s4",
      name: "eris-22",
      harness: "codex",
      model: "gpt-6-sol",
      directory: "/work/app",
      state: "working",
    };
    const labels = {
      "herdr.space": "sp-1",
      "herdr.tab": "tab-1",
      "ork.task": "4",
      "ork.harness": "codex",
      "ork.model": "gpt-6-sol",
      "ork.focus": "Fix the parser",
    };
    const known = { ...labels, "ork.session": "s4", "ork.name": "eris-22", "ork.state": "working" };
    const show = (own, status) =>
      agentDirectory({
        allSpaces: true,
        terminals: [
          { address: "t12", parent: "t1", state: "live", cwd: "/work/app", program: {}, labels: own },
        ],
        panes: [{ pane: "p2", tab: "tab-1", terminal: "t12" }],
        agents: [],
        peers: extractSessionsFromStatus(status),
      }).rows;

    // The status can be older than the labels.
    for (const [own, status, name] of [
      [labels, { runs: [run] }, "t12"],
      [known, { runs: [run] }, "eris-22"],
      [known, { sessions: [session], runs: [] }, "eris-22"],
    ]) {
      const rows = show(own, status);
      assert.deepEqual(rows.map((r) => [r.terminal, r.fullName, r.hasPane]), [["t12", name, true]]);
      assert.equal(rows[0].task, "Fix the parser");
    }
    // One without a pane is still there.
    assert.deepEqual(show(known, { runs: [{ ...run, id: 5 }] }).map((r) => r.runId), [null, 5]);
  });

  it("never joins a remote ork.run terminal with a local run of the same number", () => {
    const peers = extractSessionsFromStatus({
      now: 1_700_000_100,
      sessions: [],
      runs: [
        {
          id: 4,
          kind: "run",
          harness: "codex",
          model: "gpt-6-sol",
          effort: "high",
          directory: "/work/local-repo",
          caller: "phobos-a1",
          started: 1_700_000_050,
          seconds: null,
          failure: null,
        },
      ],
    });

    const { rows } = agentDirectory({
      allSpaces: true,
      terminals: [
        {
          address: "devbox/t9",
          machine: "devbox",
          state: "live",
          cwd: "/home/dev/remote-repo",
          program: { key: "agy", name: "Antigravity", agent: true },
          labels: {
            "ork.run": "4",
            "ork.harness": "antigravity",
            "ork.model": "gemini-3.8-flash-high",
            "ork.state": "working",
            "ork.focus": "Remote worker task",
          },
        },
      ],
      panes: [],
      agents: [],
      peers,
    });

    assert.equal(rows.length, 2);
    const remoteRun = rows.find((r) => r.terminal === "devbox/t9");
    const localRun = rows.find((r) => !r.terminal && r.runId === 4);
    assert.ok(remoteRun);
    assert.ok(localRun);
    assert.equal(remoteRun.machine, "devbox");
    assert.equal(remoteRun.harness, "Agy");
    assert.equal(remoteRun.task, "Remote worker task");
    assert.equal(localRun.machine, null);
    assert.equal(localRun.harness, "Codex");
    assert.equal(localRun.cwd, "/work/local-repo");
  });

  it("orders inbox sections, scopes snoozes, filters idle rows, and emits notifications", () => {
    const now = 1_700_000_000_000;
    const rows = [
      { id: "1", key: "1", terminal: "t1", shortName: "ares", harness: "Claude", status: "blocked", since: now - 5000, task: "Approve" },
      { id: "2", key: "2", terminal: "t2", shortName: "eris", harness: "Codex", status: "done", since: now - 30_000, task: "Built" },
      { id: "3", key: "3", terminal: "t3", shortName: "nix", harness: "Agy", status: "working", since: now - 10_000, task: "Testing" },
      { id: "4", key: "4", terminal: "t4", shortName: "io", harness: "Claude", status: "idle", since: now - 90_000, cwd: "/project/Atlas" },
    ];
    const inbox = attentionInbox(rows, [], {}, now);
    assert.equal(inbox.waiting.length, 1);
    assert.equal(inbox.recent.length, 1);

    const snoozedInbox = attentionInbox(rows, [], { [inbox.waiting[0].key]: now + 60_000 }, now);
    assert.equal(snoozedInbox.waiting.length, 0);
    assert.equal(snoozedInbox.snoozed.length, 1);

    const grouped = groupInbox(rows, inbox, true, "");
    assert.deepEqual(
      grouped.visible.map((r) => r.shortName),
      ["ares", "eris", "nix", "io"],
    );

    const step1 = detectNotificationTransitions(new Map(), [
      { terminal: "t3", shortName: "nix", harness: "Agy", status: "working", task: "Testing" },
    ]);
    assert.equal(step1.notifications.length, 0);
    const step2 = detectNotificationTransitions(step1.nextMap, [
      { terminal: "t3", shortName: "nix", harness: "Agy", status: "done", task: "Testing" },
    ]);
    assert.equal(step2.notifications.length, 1);
    assert.equal(step2.notifications[0].title, "nix finished");
  });

  it("shows only matching live terminal reports and trims screen snapshots", () => {
    const rep = agentReport(
      { status: "blocked", status_ms: 200, report: { state: "blocked", kind: "permission", msg: "Run cargo test" } },
      "blocked",
      150,
    );
    assert.equal(rep.attention, "Permission needed · Run cargo test");
    assert.deepEqual(
      agentReport(
        { status: "idle", status_ms: 100, report: { state: "blocked", kind: "question", msg: "Old" } },
        "blocked",
        150,
      ),
      {},
    );

    const lines = formatTerminalRows({
      rows: [
        { cells: [{ text: "o" }, { text: "k" }, { text: " " }] },
        { cells: [{ text: " " }] },
      ],
    });
    assert.deepEqual(lines, ["ok"]);
    const snap = buildTelemetrySnapshot({ sessions: [], runs: [] }, [], []);
    assert.deepEqual(snap.fuelStrip, []);
  });
});

describe("coordination", () => {
  it("uses exact local checkout paths and excludes ambiguous sessions and non-repositories", () => {
    const prefix = "/app/" + "long-subdirectory/".repeat(12);
    const base = { state: "working", project: "/app/.git", worktree: prefix + "first" };
    const a = { id: "a", ...base };
    const b = { id: "b", ...base };
    const rows = [{ session: "a" }, { session: "b" }];
    assert.equal(sharedCheckouts([a, b, a], rows)[0].members.length, 2);
    assert.deepEqual(sharedCheckouts([a, { ...b, worktree: prefix + "second" }], rows), []);
    assert.deepEqual(sharedCheckouts([a, b], [rows[0], { session: "b", terminal: "remote/t1" }]), []);
    assert.deepEqual(sharedCheckouts([a, b], rows.concat(rows[1])), []);
    assert.deepEqual(sharedCheckouts([a, b].map((s) => ({ ...s, project: s.worktree })), rows), []);
    assert.deepEqual(sharedCheckouts([a, { ...b, asking: { main: 12 } }], rows), []);
  });

  it("shares only a queue count and timestamp for the tab and clears it on refresh failure", () => {
    const data = { now: 20, gate: { queue: [{ holder: { directory: "/app", command: "build" } }] } };
    assert.deepEqual(buildTelemetrySnapshot(data).gateWait, { count: 1, asOf: 20 });
    assert.equal(buildTelemetrySnapshot(data, [], [], true).gateWait, null);
    assert.equal(buildTelemetrySnapshot({ gate: { is_taken: false } }).gateWait, null);
  });
});
