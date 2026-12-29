// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import {
  focused,
  hc,
  window as herdrWindow,
  layoutOptions,
  run,
  setAgentOrder,
  settings,
  shared,
  spaces,
  terminals,
} from "herdr";
import { visibleAgents as agents } from "./shared/restored.js";
import { refreshBackground } from "./shared/resume.js";

import {
  appIcon,
  groupedBySpace,
  labelsFor,
  mark,
  renderAgentRow,
  renderAgentSubRow,
  sections,
  urgency,
} from "./agent-rows.js";
import {
  AMP_STREAMING_KEY,
  AMP_TOKENS,
  ampMonoFont,
  resolveAmpPalette,
} from "./shared/amp-palette.js";
import {
  ampAnimatedDrawer,
  ampChevron,
  ampCountBadge,
  ampGrooves,
  applySectionBand,
} from "./shared/amp-ui.js";

export { groupedBySpace };

const HELPERS_FOLDED_KEY = "helpers.folded";
const IDLE_OPEN_KEY = "idle.open";
const AGENTS_CHANGED_KEY = "agents.changed";
const PENDING_PINS_KEY = "agents.pendingPins";

// Agent address -> helpers folded (true) or shown (false), as the person last chose.
function helperChoices() {
  try {
    const value = JSON.parse(localStorage.getItem(HELPERS_FOLDED_KEY) ?? "{}");
    return value && typeof value === "object" && !Array.isArray(value) ? value : {};
  } catch {
    return {};
  }
}

const saveHelperChoices = (choices) =>
  localStorage.setItem(HELPERS_FOLDED_KEY, JSON.stringify(choices));

export class AgentList {
  constructor(cx, persist) {
    this.persist = persist;
    this.idleOpen = localStorage.getItem(IDLE_OPEN_KEY) === "true";
    this.folded = new Set();
    this.sectionHeights = new Map();
    this.sectionClosing = new Map();
    this.pendingPins = new Map();
    this.writingPins = new Set();
    this.restoringPins = new Set();
    try {
      this.changed = JSON.parse(localStorage.getItem(AGENTS_CHANGED_KEY) ?? "{}");
    } catch {
      this.changed = {};
    }
    if (!this.changed || typeof this.changed !== "object" || Array.isArray(this.changed)) {
      this.changed = {};
    }

    if (persist) {
      cx.spawn(refreshBackground);
      cx.timer.every(30_000, (timerCx) => {
        timerCx.spawn(refreshBackground);
        if (herdrWindow()?.visible && agents().length) timerCx.notify();
      });
    }
  }

  restorePins(all) {
    const stored = localStorage.getItem(PENDING_PINS_KEY);
    if (!stored) return;
    let pins;
    try {
      pins = JSON.parse(stored);
    } catch {
      return;
    }
    if (!Array.isArray(pins) || !pins.length) return;

    const live = new Map(
      all.filter((terminal) => terminal.state === "live")
        .map((terminal) => [terminal.address, terminal]),
    );
    const pending = pins.filter((address) => {
      if (typeof address !== "string" || !address) return false;
      const terminal = live.get(address);
      if (!terminal || terminal.labels?.["herdr.pinned"]) {
        this.restoringPins.delete(address);
        return !terminal;
      }
      if (!this.restoringPins.has(address)) {
        this.restoringPins.add(address);
        run("terminal.pin", { terminal: address, pinned: true });
      }
      return true;
    });
    if (pending.length !== pins.length) {
      localStorage.setItem(PENDING_PINS_KEY, JSON.stringify(pending));
    }
  }

  togglePin(agent, cx) {
    const request = this.pendingPins.get(agent.address);
    this.writePin(agent.address, !(request?.visible ? request.pinned : agent.pinned), cx);
  }

  writePin(address, pinned, cx) {
    const request = { pinned, accepted: false, visible: true };
    this.pendingPins.set(address, request);
    this.hovered = null;
    cx.notify();
    cx.timer.after(4000, (timerCx) => {
      if (this.pendingPins.get(address) !== request) return;
      request.visible = false;
      if (request.accepted) this.pendingPins.delete(address);
      timerCx.notify();
    });

    if (this.writingPins.has(address)) return;
    this.writingPins.add(address);
    cx.spawn(async (asyncCx) => {
      try {
        for (
          let next = this.pendingPins.get(address);
          next;
          next = this.pendingPins.get(address)
        ) {
          let accepted = false;
          try {
            const result = await hc(["label", address, `herdr.pinned=${next.pinned ? "1" : ""}`]);
            accepted = result.code === 0;
          } catch {}
          if (this.pendingPins.get(address) !== next) continue;
          if (accepted && next.visible) next.accepted = true;
          else this.pendingPins.delete(address);
          asyncCx.notify();
          break;
        }
      } finally {
        this.writingPins.delete(address);
      }
    });
  }

  track(list, now) {
    let dirty = false;
    for (const a of list) {
      const status = a.status === "done" ? "idle" : a.status;
      const previous = this.changed[a.address];
      if ((previous?.s ?? previous?.status) === status) continue;
      this.changed[a.address] = { s: status, at: now };
      dirty = true;
    }
    if (!dirty) return;
    const addresses = new Set(list.map((a) => a.address));
    for (const [address, entry] of Object.entries(this.changed)) {
      if (!addresses.has(address) && now - entry.at > 30 * 86_400_000) {
        delete this.changed[address];
      }
    }
    if (this.persist) {
      const choices = helperChoices();
      const stale = Object.keys(choices).filter((a) => !addresses.has(a) && !(a in this.changed));
      if (stale.length) {
        for (const a of stale) delete choices[a];
        saveHelperChoices(choices);
      }
      localStorage.setItem(AGENTS_CHANGED_KEY, JSON.stringify(this.changed));
    }
  }

  rows(t, rail) {
    const all = terminals();
    if (this.persist) this.restorePins(all);
    const focus = focused();
    const shown = focus?.shown || focus?.terminal || (!focus?.pane && focus?.agent);
    const list = agents().map((source) => {
      const agent = focus ? { ...source, focused: shown === source.address } : source;
      const request = this.pendingPins.get(agent.address);
      if (!request?.visible) return agent;
      if (request.accepted && agent.pinned === request.pinned) {
        this.pendingPins.delete(agent.address);
        return agent;
      }
      return { ...agent, pinned: request.pinned };
    });
    const labelsByAddress = new Map(all.map((k) => [k.address, k.labels]));
    const listed = new Map(list.map((a) => [a.address, a.status]));
    const families = new Map();
    for (const k of all) {
      if (!k.parent || k.state !== "live") continue;
      if (!families.has(k.parent)) families.set(k.parent, []);
      families.get(k.parent).push(k);
    }
    const tree = (parent, lead = []) => {
      const members = families.get(parent) ?? [];
      return members.flatMap((k, i) => {
        const last = i === members.length - 1;
        const status =
          listed.get(k.address) ??
          (k.status === "error" ? "blocked" : k.status === "done" ? "idle" : k.status);
        return [
          { terminal: k, status, lines: [...lead, last ? "└" : "├"] },
          ...tree(k.address, [...lead, last ? "" : "│"]),
        ];
      });
    };
    const helpers = new Map(list.map((a) => [a.address, tree(a.address)]));
    const nested = new Set([...helpers.values()].flatMap((ks) => ks.map((k) => k.terminal.address)));
    const status = (a) =>
      [
        a.status,
        ...helpers.get(a.address).map((k) => (k.status === "done" ? "idle" : k.status)),
      ].reduce((top, next) => (urgency(next) > urgency(top) ? next : top), null);
    const now = Date.now();
    this.track(list, now);
    const top = list.filter((a) => rail || a.pinned || !nested.has(a.address))
      .map((a) => ({ agent: a, state: status(a) }));
    const byPriority = !groupedBySpace();
    if (byPriority) {
      top.sort(
        (a, b) =>
          urgency(b.state) - urgency(a.state) ||
          this.changed[b.agent.address].at - this.changed[a.agent.address].at ||
          b.agent.seq - a.agent.seq,
      );
    }
    const pinned = top.filter((item) => item.agent.pinned);
    const rest = top.filter((item) => !item.agent.pinned);

    const ordered = [...pinned, ...rest];
    setAgentOrder(ordered.map(({ agent }) => agent.address));
    const p = resolveAmpPalette(t, settings(), shared);
    if (rail) {
      const streamingMap = shared(AMP_STREAMING_KEY) || {};
      return ordered.map(({ agent: a }, i) =>
        h_flex().flex_none().justify_center().child(
            h_flex().id(`agent-${a.address}`).w(36).h(26).px(1).gap(3).rounded(2).flex_none()
              .items_center().when(a.focused, (el) => el.bg(p.rowActiveBg))
              .hover((s) => s.bg(t.hover)).tooltip(`${a.space_name} · ${a.tab_name}`)
              .on_click(() => run("pane.focus", { pane: a.pane })).child(
                h_flex().flex_1().min_w(0).justify_end().child(
                    appIcon(a.program, 15, t) ??
                      div().text_color(a.focused ? t.foreground : t.muted).child(String(i + 1)),
                  ),
              ).child(
                mark(
                  t,
                  p,
                  a.status,
                  true,
                  Boolean(a.pane && streamingMap[a.pane]),
                  `rail-${a.address}`,
                ),
              ),
          ),
      );
    }

    const titles = labelsFor(ordered.map(({ agent }) => agent));
    const spaceColors = shared("space.colors") || {};
    const activeSpaceId = spaces().find((s) => s.active)?.id || "";
    const groups = pinned.length ? [{ id: "pinned", label: "PINNED", members: pinned }] : [];
    if (byPriority) {
      for (const item of rest) {
        const { state } = item;
        const section = state ?? "idle";
        const id = `status-${section}`;
        if (groups.at(-1)?.id === id) groups.at(-1).members.push(item);
        else groups.push({ id, label: sections[section], members: [item], state: section });
      }
    } else {
      const bySpace = new Map();
      for (const item of rest) {
        const sid = item.agent.space || item.agent.space_name || "other";
        let g = bySpace.get(sid);
        if (!g) {
          g = {
            id: `space-${sid}`,
            spaceId: sid,
            label: (item.agent.space_name || "OTHER").toUpperCase(),
            members: [],
            state: null,
            colorToken: spaceColors[sid] || null,
          };
          bySpace.set(sid, g);
        }
        g.members.push(item);
      }
      const spaceGroups = [...bySpace.values()].sort((a, b) => {
        if (a.spaceId === activeSpaceId && b.spaceId !== activeSpaceId) return -1;
        if (b.spaceId === activeSpaceId && a.spaceId !== activeSpaceId) return 1;
        return a.label.localeCompare(b.label);
      });
      for (const g of spaceGroups) {
        g.members.sort(
          (a, b) =>
            urgency(b.state) - urgency(a.state) ||
            this.changed[b.agent.address].at - this.changed[a.agent.address].at ||
            b.agent.seq - a.agent.seq,
        );
        groups.push(g);
      }
    }

    const monoFont = ampMonoFont(settings(), shared);
    const reduceMotion = settings().reduce_motion === true;
    const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
    return groups.flatMap(({ id, label, members, state, colorToken }, groupIndex) => {
      const idle = state === "idle";
      const isSpaceGroup = id.startsWith("space-");
      const open = idle ? this.idleOpen : !this.folded.has(id);
      const isClosing = this.sectionClosing.has(id);
      const topStatus = members.reduce(
        (acc, { agent }) => (urgency(agent.status) > urgency(acc) ? agent.status : acc),
        null,
      );
      const spaceChipColor =
        isSpaceGroup && colorToken
          ? /^#[0-9a-f]{6}$/iu.test(colorToken)
            ? colorToken
            : t[colorToken] || t.accent
          : null;
      const accentColor =
        id === "pinned"
          ? t.accent
          : isSpaceGroup
            ? p.sectionLabel
            : idle
              ? t.dim
              : state === "blocked"
                ? t.blocked
                : t.muted;
      const countColor =
        id === "pinned"
          ? p.lcdPeak
          : state === "blocked"
            ? t.blocked
            : state === "done"
              ? p.lcdDone
              : p.lcdUnitFocus;
      const current = members.some(
        ({ agent }) =>
          agent.focused || helpers.get(agent.address).some((k) => k.terminal.address === shown),
      );
      const header = applySectionBand(
        h_flex().id(`agent-section-${id}`).mt(groupIndex === 0 ? 0 : 8),
        p,
        { px: AMP_TOKENS.gutter.side, interactive: true },
      ).on_click((_e, cx) => {
          const prevTimer = this.sectionClosing.get(id);
          if (prevTimer) {
            prevTimer.cancel?.();
            this.sectionClosing.delete(id);
          }
          if (open && !reduceMotion && cx?.timer) {
            const timer = cx.timer.after(AMP_TOKENS.motion.normal + 25, (endCx) => {
              this.sectionClosing.delete(id);
              endCx.notify();
            });
            this.sectionClosing.set(id, timer);
          }
          if (idle) {
            this.idleOpen = !open;
            if (this.persist) localStorage.setItem(IDLE_OPEN_KEY, String(this.idleOpen));
          } else if (open) this.folded.add(id);
          else this.folded.delete(id);
          cx.notify();
        }).child(ampChevron(`side-grp-chevron-${id}`, open, t.dim, 11, reduceMotion)).child(
          spaceChipColor
            ? div().size(6).flex_none().rounded(1.5).bg(spaceChipColor)
            : div().size(4.5).flex_none().rounded_full().bg(accentColor),
        ).child(
          etched(
            div().flex_none().text_size(AMP_TOKENS.type.badge).font_semibold()
              .text_color(idle ? t.muted : accentColor).truncate().child(label),
          ),
        ).child(ampGrooves(p, 2, 8)).when(!open && current, (el) =>
          el.child(div().text_size(11).text_color(t.accent).tooltip("Current session").child("◆")),
        ).when(!open && !byPriority && topStatus && topStatus !== "idle", (el) =>
          el.child(mark(t, p, topStatus, true, false, `grp-${id}`)),
        ).child(ampCountBadge(members.length, countColor, p, monoFont));

      const choices = helperChoices();
      const shouldPaint = open || isClosing;
      const measured = this.sectionHeights.get(id);
      const targetHeight = open ? (measured ?? null) : 0;
      const bodyRows = shouldPaint
        ? members.flatMap(({ agent: a }) => {
            const kids = helpers.get(a.address);
            const forced = kids.some((k) => k.status === "blocked" || k.terminal.address === shown);
            const folded = (choices[a.address] ?? layoutOptions().helpers === "folded") && !forced;
            const onToggleHelpers = (_e, cx) => {
              cx.stop_propagation();
              saveHelperChoices({ ...helperChoices(), [a.address]: !folded });
              cx.notify();
            };
            return [
              renderAgentRow(
                this,
                t,
                a,
                titles.get(a.address),
                kids,
                now,
                byPriority,
                folded,
                forced,
                labelsByAddress.get(a.address),
                onToggleHelpers,
              ),
              ...(folded
                ? []
                : kids.map((k) => renderAgentSubRow(t, a.address, k, shown, listed, byPriority))),
            ];
          })
        : [];
      const body = ampAnimatedDrawer(`side-sec-body-${id}`, targetHeight, open, reduceMotion).when(
        shouldPaint,
        (el) =>
          el.child(
            v_flex().w_full().flex_none().on_size_change(({ height }, sizeCx) => {
                const zoom = Number(settings().zoom) || 1;
                const next = Math.ceil(height / zoom);
                if (next > 0 && next !== this.sectionHeights.get(id)) {
                  this.sectionHeights.set(id, next);
                  sizeCx.notify();
                }
              }).children(bodyRows),
          ),
      );
      return [header, body];
    });
  }
}
