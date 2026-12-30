// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Both strips share tab navigation and per-space panel selection.
import { h_flex, ScrollHandle } from "gpui-base";
import { div, View } from "gpui-kit";
import { checking, layout, nextCommand, props, run, setShared, shared, spaces, theme } from "herdr";
import {
  DEFAULT_SIDEBAR_WIDTH, findNode, hideSidebar, isExpandedWidth, railWidth, resizeSidebar,
  shownPanel, showSidebar, sidebarMode, sidebarWidthKey,
} from "./sidebar.js";

const PANELS_STORAGE_KEY = "ork.panels";

export function tabCaption(name, location, width) {
  // Give the task priority. The tooltip and overflow list always keep the full location.
  const room = width >= 210 && (width >= 310 || name.length * 7 + (location?.length || 0) * 6.5 + 19 <= width);
  return h_flex().min_w(0).max_w(width).items_center().gap(9)
    .child(div().min_w(0).truncate().child(name))
    .when(Boolean(location) && room, (row) => row
      .child(div().w(1).h(12).bg(theme().muted).opacity(0.35).flex_none())
      .child(div().min_w(0).max_w(width * 0.45).flex_none().truncate().text_size(10.5).opacity(0.75).child(location)));
}

function savedPanels() {
  try {
    const parsed = JSON.parse(localStorage.getItem(PANELS_STORAGE_KEY) ?? "{}");
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed;
  } catch {
    // Ignore malformed localStorage entries.
  }
  return {};
}

export class TabStrip extends View {
  init(_props, cx) {
    this.isDisposed = false;
    if (props()?.hidden) {
      this.menu = {
        ids: props().hidden,
        at: 0,
        focus: cx.focus_handle(),
        scroll: ScrollHandle.new(),
      };
      this.menu.focus.focus();
      return;
    }
    this.pressed = null;
    this.scroll = ScrollHandle.new();
    this.swipe = { acc: 0, steps: 0, at: 0, last: 0 };
    this.shown = [];
    this.widths = new Map();
    this.edges = { left: [], right: [] };

    if (checking()) return;
    this.startCommandLoop(cx);
  }

  close() {
    this.isDisposed = true;
    this.measuring?.cancel?.();
    this.measuring = null;
    this.menu?.focus?.release?.();
  }

  startCommandLoop(cx) {
    cx.spawn(async (asyncCx) => {
      while (!this.isDisposed) {
        const command = await nextCommand();
        if (this.isDisposed) return;
        const space = spaces().find((s) => s.active);
        const root = layout();
        const panel = findNode(root, "panel");
        const body = findNode(root, "panel-body");
        const isOrkShown = Boolean(panel && !panel.hidden && body?.active === "ork");
        if (command === "toggle") {
          this.choosePanel(space, isOrkShown ? null : "ork", asyncCx);
        } else if (command === "open") {
          this.choosePanel(space, "ork", asyncCx);
        } else if (command === "close" && isOrkShown) {
          this.choosePanel(space, null, asyncCx);
        }
        asyncCx.notify();
      }
    });
  }

  measure(cx) {
    if (this.shown.length === 0 || this.measuring) return;
    this.measuring = cx.timer.after(30, (timerCx) => {
      this.measuring = null;
      const next = this.hidden();
      const key = (edge) => `${edge.left}|${edge.right}`;
      if (key(next) === key(this.edges)) return;
      this.edges = next;
      timerCx.notify();
    });
  }

  hidden() {
    const off = this.scroll.offset().x;
    const view = this.scroll.viewport_size().width;
    const left = [];
    const right = [];
    if (view <= 0) return { left, right };
    let x = 0;
    for (const { id } of this.shown) {
      const width = this.widths.get(id);
      if (width === undefined) return this.edges;
      if (x < off - 1) left.unshift(id);
      else if (x + width > off + view + 1) right.push(id);
      x += width;
    }
    return { left, right };
  }

  savePanel(spaceId, value) {
    const panels = savedPanels();
    if (checking() || panels[spaceId] === value) return;
    localStorage.setItem(PANELS_STORAGE_KEY, JSON.stringify({ ...panels, [spaceId]: value }));
  }

  showPanel(value, cx) {
    const pending = { want: value };
    this.pending = pending;
    cx.timer.after(1000, (timerCx) => {
      if (this.pending !== pending) return;
      this.pending = null;
      timerCx.notify();
    });
    if (value) {
      run("layout.select", { stack: "panel-body", child: value });
      run("layout.show", { id: "panel" });
    } else {
      run("layout.hide", { id: "panel" });
    }
  }

  choosePanel(space, value, cx) {
    if (space) this.savePanel(space.id, value);
    this.showPanel(value, cx);
  }

  syncSidebar(sidebar) {
    const previous = this.sidebarMode;
    const mode = sidebarMode();
    this.sidebarMode = mode;
    if (!sidebar) return;

    const width = sidebar.size?.px ?? DEFAULT_SIDEBAR_WIDTH;
    if (mode === "hide" && !isExpandedWidth(width) && (previous === "rail" || sidebar.hidden)) {
      if (previous === "rail" && !sidebar.hidden) hideSidebar();
      const remembered = shared(sidebarWidthKey());
      resizeSidebar(isExpandedWidth(remembered) ? remembered : DEFAULT_SIDEBAR_WIDTH);
    } else if (mode === "rail" && previous === "hide" && sidebar.hidden) {
      if (isExpandedWidth(width)) setShared(sidebarWidthKey(), width);
      resizeSidebar(railWidth());
      showSidebar();
    }
  }

  wheel(event) {
    if (event.delta_lines) {
      if (event.delta_lines.y) run(event.delta_lines.y > 0 ? "tab.prev" : "tab.next");
      return;
    }
    const swipe = this.swipe;
    const now = Date.now();
    if (event.touch_phase === "started" || now - swipe.at > 250 || event.delta.y * swipe.acc < 0) {
      Object.assign(swipe, { acc: 0, steps: 0 });
    }
    swipe.at = now;
    swipe.acc += event.delta.y;
    const need = swipe.steps ? 60 : 20;
    if (Math.abs(swipe.acc) < need || now - swipe.last < 100) return;
    swipe.acc -= Math.sign(swipe.acc) * need;
    swipe.steps += 1;
    swipe.last = now;
    run(event.delta.y > 0 ? "tab.prev" : "tab.next");
  }

  syncPanel(space, panel, body, enabled, cx) {
    if (!space || !panel) return;
    const now = shownPanel(panel, body);
    const stored = savedPanels()[space.id];
    if (space.id !== this.space) {
      const isSwitching = this.space !== undefined;
      this.space = space.id;
      this.pending = null;
      const want = enabled.includes(stored) ? stored : null;
      if (isSwitching && want !== now) {
        this.showPanel(want, cx);
        return;
      }
    }
    if (this.pending && this.pending.want !== now) return;
    this.pending = null;
    if (now !== null || typeof stored !== "string" || enabled.includes(stored)) {
      this.savePanel(space.id, now);
    }
  }
}
