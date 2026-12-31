// Go to addresses each matching pane individually, even in a split tab.
import { div, svg, View } from "gpui-kit";
import { h_flex, Input, InputState, ScrollHandle, v_flex } from "gpui-base";
import { checking, closeOverlay, machines, props, run, settings, shared, spaces, theme } from "herdr";
import { ampMonoFont } from "./shared/amp-palette.js";
import { agentTitle, contextLine, helperDestinations, navigationPanes } from "./shared/navigation.js";

function destinations(query) {
  const panes = navigationPanes();
  const helpers = query ? helperDestinations(panes) : [];
  const rows = [];
  for (const space of spaces()) {
    const where = contextLine(space.name, space.machine || "Local");
    for (const tab of space.tabs) {
      const members = panes.filter((p) => p.tab === tab.id);
      const agents = members.filter((p) => p.agent);
      const targets = agents.length ? [...agents] : [members[0]];
      targets.push(...helpers.filter((p) => p.tab === tab.id));
      for (const pane of targets) {
        const { alias, full, live, model, name, update, waits } = pane?.agent ?? {};
        const program = pane?.program?.name;
        const fallback = (tab.named && tab.name) || pane?.name || (program || "Tab") + " " + (tab.index || tab.name);
        const title = pane?.agent ? agentTitle(pane, tab) : fallback;
        const detail = contextLine(pane?.peek && "Preview", where,
          tab.named && tab.name !== title && tab.name, program !== title && program);
        const fields = [title, alias, full, live, name, tab.name, detail, pane?.name, pane?.title, pane?.cwd, pane?.branch, model, update];
        if (query && !fields.some((s) => s?.toLowerCase().includes(query))) continue;
        const status = pane?.status || tab.status;
        const current = !pane?.peek && space.active && tab.active && (agents.length <= 1 || pane.focused);
        const canClose = !pane?.peek && members.length === 1 && !(tab.panes > 1);
        rows.push({ title, detail, alias: alias !== title && alias, full, update, waits, status, current, tab: tab.id, canClose,
          pane: pane?.agent && pane.pane, peek: pane?.peek && pane.terminal });
      }
    }
    if (!space.tabs.length && where.toLowerCase().includes(query)) {
      rows.push({ title: where, command: "space.select", args: { id: space.id } });
    }
  }
  rows.sort((a, b) => Number(b.status === "blocked") - Number(a.status === "blocked"));
  if (!query) {
    rows.push({ title: "New tab", command: "tab.new" }, { title: "New space", command: "space.new", args: { machine: "" } });
    for (const { name, layout } of machines()) {
      if (name && layout === "ready") rows.push({ title: "New space on " + name, command: "space.new", args: { machine: name } });
    }
  }
  return rows;
}

export default class GoTo extends View {
  init(_props, cx) {
    this.input = InputState.new({ placeholder: "Go to a tab, space or agent…" });
    this.handle = cx.focus_handle();
    this.scroll = ScrollHandle.new();
    this.input.on("change", (_e, eventCx) => {
      this.at = 0;
      this.scroll.scroll_to_item(0);
      eventCx.notify();
    });
    this.input.on("submit", () => this.go(this.rows()[this.at]));
    this.input.focus();
    if (!checking()) this.refocus = cx.timer.after(600, () => this.input.focus());
    this.at = Math.max(0, this.rows().findIndex((row) => row.current));
    this.scroll.scroll_to_item(this.at);
  }

  close() {
    this.refocus?.cancel();
    this.input.release();
    this.handle.release();
    this.scroll.release();
  }

  rows() {
    return destinations(this.input.value().trim().toLowerCase());
  }

  go(row) {
    if (!row) return;
    closeOverlay(props().overlay);
    if (row.command) run(row.command, row.args || {});
    else if (row.peek) run("terminal.peek", { terminal: row.peek });
    else if (row.pane) run("pane.focus", { pane: row.pane });
    else run("tab.select", { id: row.tab });
  }

  render() {
    const t = theme();
    const rows = this.rows();
    this.at = Math.max(0, Math.min(this.at, rows.length - 1));
    const rowView = (row, i) => {
      const mark = row.status === "blocked" ? "Needs you" : row.waits && "Waiting";
      const color = row.waits ? t.accent : t[row.status];
      const hint = contextLine(row.title, row.full || row.alias, row.update, row.detail, mark || row.status);
      return h_flex().id("destination-" + i).w_full().flex_none().items_center().gap(10).py(7).px(10).rounded(5)
        .cursor_pointer().accessibility_label(hint).tooltip(hint).on_click(() => this.go(row))
        .when(i === this.at, (el) => el.bg(t.selected)).hover((s) => s.bg(t.hover))
        .child(div().flex_none().w(12).text_color(color || t.muted).child(row.command?.endsWith(".new") ? "+" : "●"))
        .child(v_flex().min_w(0).flex_1().gap(2)
          .child(div().truncate().font_medium().child(row.title))
          .when(Boolean(row.detail), (el) => el.child(div().truncate().text_size(11).text_color(t.muted).child(row.detail))))
        .when(Boolean(row.alias), (el) => el.child(div().max_w(148).truncate().text_color(t.accent).child(row.alias)))
        .when(Boolean(mark), (el) => el.child(div().text_size(11).text_color(color).child(mark)));
    };
    return v_flex().id("go-to").track_focus(this.handle).font_family(ampMonoFont(settings(), shared)).text_size(13)
      .w_full().min_h(0).p(14).gap(10).bg(t.popover).text_color(t.foreground)
      .on_key_down((e, cx) => {
        if (e.key === "escape") closeOverlay(props().overlay);
        else if (rows.length && (e.key === "down" || e.key === "up")) {
          this.at = (this.at + (e.key === "down" ? 1 : rows.length - 1)) % rows.length;
          this.scroll.scroll_to_item(this.at);
        } else if (e.key === "d" && e.modifiers?.control && rows[this.at]?.canClose) {
          closeOverlay(props().overlay);
          run("tab.close", { id: rows[this.at].tab });
        } else return;
        cx.stop_propagation();
        cx.notify();
      })
      .child(h_flex().items_center().gap(8).px(10).h(36).flex_none().border_1().border_color(t.accent).rounded(6).bg(t.background)
        .child(svg("mods/workspace-chrome/search.svg").size(15).text_color(t.muted))
        .child(Input.new(this.input).flex_1().h_full().text_color(t.foreground))
        .child(div().id("close-picker").p(5).text_size(11).cursor_pointer().text_color(t.muted).tooltip("Close")
          .on_click(() => closeOverlay(props().overlay)).child("Esc")))
      .when(!rows.length, (el) => el.child(div().p(12).text_color(t.muted).child("No matches in any space")))
      .when(rows.length > 0, (el) => el.child(v_flex().id("results").min_h(0).max_h(360)
        .overflow_y_scrollbar().track_scroll(this.scroll).children(rows.map(rowView))));
  }
}
