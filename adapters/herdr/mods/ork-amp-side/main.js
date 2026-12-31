// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
// Subtle Winamp-inspired sidebar (`ork-amp-side`) for Herdr Desktop (`layouts/ork-amp.json`).
// Recessed LCD command bar, grooved metallic section headers, and brushed-metal footer switches.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, ScrollHandle, v_flex } from "gpui-base";
import { div, image, View } from "gpui-kit";
import {
  checking,
  window as herdrWindow,
  keys,
  layout,
  openOverlay,
  props,
  run,
  setShared,
  settings,
  shared,
  spaces,
  terminals,
  theme,
  updates,
} from "herdr";
import { visibleAgents as agents } from "./shared/navigation.js";

import { AgentList, groupedBySpace } from "./agents.js";
import { formatShortcut, icon, SidebarMenu } from "./menus.js";
import {
  AMP_AGENTS_SORT_KEY,
  ampMonoFont,
  publishAmpTheme,
} from "./shared/amp-palette.js";
import {
  ampBrushedBg as brushedBg,
  ampCountBadge,
  ampGrooves as sectionGrooves,
  ampSegmentedSwitch,
  ampVfdGlassBg,
} from "./shared/amp-ui.js";
import {
  DEFAULT_SIDEBAR_WIDTH,
  findNode,
  isExpandedWidth,
  rememberWidth,
  SIDEBAR,
  sidebarMode,
  toggleSidebar,
} from "./shared/sidebar.js";
import { countBlockedWorkers } from "./shared/worker.js";
import { SpaceList } from "./spaces.js";

export default class AmpSide extends View {
  init(_props, cx) {
    const options = props();
    if (options?.menu) {
      this.menu = new SidebarMenu(options, cx);
      return;
    }
    this.part = options?.part ?? "spaces";
    const persist = !checking();
    if (this.part === "spaces") {
      this.spaces = new SpaceList(cx, persist);
      this.scroll = ScrollHandle.new();
    } else if (this.part === "agents") {
      this.agents = new AgentList(cx, persist);
    }
  }

  button(t, p, id, glyph, label, action) {
    return h_flex().id(id).size(24).flex_none().items_center().justify_center().rounded(2)
      .border_1().border_color("#00000000").text_color(t.dim)
      .hover((s) => s.bg(t.hover).text_color(t.foreground).border_color(p.switchBorder))
      .cursor_pointer().tooltip(label).on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(action).child(icon(glyph, 14));
  }

  // Recessed black LCD command slot
  search(t, p, mac, width) {
    const mono = ampMonoFont(settings(), shared);
    const hint = formatShortcut(
      keys().find((k) => k.section === "global" && k.action === "app.palette")?.keys,
      mac,
    );
    return div().flex_1().min_w(0).h(28).rounded(2).border_r_1().border_b_1()
      .border_color(p.lcdInsetLight).child(
        h_flex().id("sheet-search").relative().size_full().overflow_hidden().items_center()
          .px(8).gap(7).rounded(2).border_t_1().border_l_1().border_color(p.lcdInsetDark)
          .bg(p.lcdBg).text_color(p.lcdUnitFocus)
          .hover((s) => s.bg(p.lcdSlotHover).text_color(p.lcdInkFocus)).cursor_pointer()
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
          .on_click(() => run("app.palette")).child(ampVfdGlassBg(p))
          .child(image("frame/welcome/herdr.png").size(14).rounded(2).flex_none()).child(
            div().flex_1().min_w(0).truncate().font_family(mono).text_size(10).font_semibold()
              .child("SEARCH OR RUN"),
          ).when(Boolean(hint) && width >= 210, (el) => {
            const tokens = mac && !hint.includes("+") ? Array.from(hint) : [hint];
            return el.child(
              h_flex().flex_none().h(16).pl(7).pr(1).gap(2).items_center().justify_center()
                .border_l_1().border_color(p.lcdDivider).font_family(mono).text_size(9.5)
                .font_medium().text_color(p.lcdUnitFocus)
                .children(tokens.map((tok) => div().flex_none().child(tok))),
            );
          }),
      );
  }

  top(t, p, narrow, mac, width) {
    const label = narrow
      ? "Expand sidebar"
      : sidebarMode() === "hide"
        ? "Hide sidebar"
        : "Fold sidebar";
    const toggle = this.button(t, p, "sheet-sidebar-toggle", "sidebar", label, toggleSidebar);
    const hasLights = mac && !herdrWindow()?.fullscreen;
    if (narrow) {
      const rail = h_flex().relative().size_full().justify_center()
        .child(brushedBg(p.barTop, p.barBot));
      return hasLights && herdrWindow()?.titlebar === "none"
        ? rail
        : rail.pt(11).items_center().child(toggle);
    }

    if (hasLights) {
      return h_flex().relative().size_full().pt(11).pr(8).items_center().justify_end()
        .child(brushedBg(p.barTop, p.barBot)).child(toggle);
    }
    return h_flex().relative().size_full().pt(11).pl(10).pr(8).gap(4).items_center()
      .child(brushedBg(p.barTop, p.barBot)).child(this.search(t, p, mac, width)).child(toggle);
  }

  agentsTitle(t, p, list) {
    const mono = ampMonoFont(settings(), shared);
    const inNeed = () => list.filter((a) => a.status === "blocked").length + countBlockedWorkers(terminals(), list);
    const needs = groupedBySpace() ? inNeed() : 0;
    return h_flex().gap(6).items_center().flex_none().child(
        div().font_family(mono).text_size(10.5).font_semibold().text_color(p.sectionLabel)
          .child("AGENTS"),
      )
      .when(list.length > 0, (el) => el.child(ampCountBadge(list.length, p.lcdPhosphor, p, mono)))
      .when(needs > 0, (el) =>
        el.child(
          div().font_family(mono).text_size(10).font_semibold().text_color(t.blocked)
            .child(`${needs} ${needs === 1 ? "NEEDS" : "NEED"} YOU`),
        ),
      );
  }

  heading(t, p, title, trailing, narrow = false) {
    return h_flex().h(28).flex_none().px(narrow ? 0 : 8).items_center().justify_between()
      .when(narrow, (el) => el.justify_center())
      .when(!narrow, (el) => el.child(title).child(sectionGrooves(p)))
      .when(Boolean(trailing), (el) => el.child(trailing));
  }

  footer(t, p, narrow) {
    const machine = spaces().find((s) => s.active)?.machine ?? null;
    const label = machine ? machine : "THIS COMPUTER";
    const openMachines = () =>
      openOverlay({
        mod: "ork-amp-side",
        kind: "popup",
        width: 220,
        height: 320,
        props: { menu: "machines" },
      });
    const { app = {}, mode } = updates() || {};
    const settingsBtn = this.button(t, p, "sheet-settings", "settings", "Settings", () =>
      run("app.settings"),
    ).relative()
      .when(Boolean(app.ready || (app.available && !(mode === "auto" && app.downloading))), (el) =>
        el.child(div().absolute().top(3).right(3).size(5).rounded_full().bg(t.accent)),
      );
    if (narrow) {
      return h_flex().relative().size_full().items_center().justify_center().gap(2).bg(t.chrome)
        .border_t_1().border_color(t.border).child(
          this.button(
            t,
            p,
            "sheet-machines",
            machine ? "server" : "monitor",
            label,
            openMachines,
          ).w(22),
        ).child(settingsBtn.w(22));
    }

    const mono = ampMonoFont(settings(), shared);
    return h_flex().relative().size_full().px(6).items_center().justify_between().bg(t.chrome)
      .border_t_1().border_color(t.border).child(
        h_flex().id("sheet-machines").h(24).min_w(0).px(4).gap(7).items_center().rounded(2)
          .border_1().border_color("#00000000").font_family(mono).text_size(10).font_semibold()
          .text_color(t.muted)
          .hover((s) => s.bg(t.hover).text_color(t.foreground).border_color(p.switchBorder))
          .cursor_pointer().on_click(openMachines)
          .child(icon(machine ? "server" : "monitor", 13))
          .child(div().min_w(0).truncate().child(label.toUpperCase()))
          .child(icon("chevron-down", 11)),
      ).child(settingsBtn);
  }

  revealSpace() {
    if (this.spaces.activeAt >= 0) this.scroll.scroll_to_item(this.spaces.activeAt);
  }

  cancelSpaceDrag(cx) {
    if (this.spaces.pressed === null) return;
    this.spaces.pressed = this.spaces.over = null;
    cx.notify();
  }

  spaceList(t, p, narrow, mac, width) {
    const searchRow = mac && !narrow && !herdrWindow()?.fullscreen;
    const allSpaces = spaces();
    const spaceRows = this.spaces.rows(t, narrow, allSpaces);
    const active = allSpaces.find((s) => s.active)?.id;
    if (
      active !== this.revealed ||
      this.spaces.activeAt !== this.revealedAt ||
      this.narrow !== narrow
    ) {
      this.revealed = active;
      this.revealedAt = this.spaces.activeAt;
      this.narrow = narrow;
      this.revealSpace();
    }
    const mono = ampMonoFont(settings(), shared);
    const spacesTitle = h_flex().gap(6).items_center().flex_none().child(
        div().font_family(mono).text_size(10.5).font_semibold().text_color(p.sectionLabel)
          .child("SPACES"),
      ).child(ampCountBadge(allSpaces.length, p.lcdPeak, p, mono));
    const addBtn = this.button(t, p, "sheet-new-space", "plus", "New space", () =>
      run("space.new"),
    );

    return v_flex().size_full().min_h(0).text_size(13).on_window_mouse_move((e, cx) => {
        if (e.pressed_button !== "left") this.cancelSpaceDrag(cx);
      }).when(searchRow, (el) =>
        el.child(h_flex().flex_none().px(8).mb(4).child(this.search(t, p, mac, width))),
      ).child(this.heading(t, p, spacesTitle, addBtn, narrow)).child(
        v_flex().id("sheet-spaces").flex_1().min_h(0).pb(6).when(narrow, (el) => el.gap(2))
          .overflow_y_scrollbar().mode("hover").track_scroll(this.scroll)
          .on_size_change((_size, cx) => {
            if (this.spaces.activeAt < 0) return;
            this.revealSpace();
            cx.notify();
          }).on_mouse_up("left", (_e, cx) => this.cancelSpaceDrag(cx)).children(spaceRows),
      );
  }

  agentList(t, p, narrow) {
    const list = agents();
    const mono = ampMonoFont(settings(), shared);
    const mode = groupedBySpace() ? "grouped" : "priority";
    const sort = ampSegmentedSwitch(
      "sheet-agent-sort",
      [
        {
          value: "priority",
          label: "STATUS",
          tooltip: "Organize agents by status (Needs you, Done, Working, Idle)",
        },
        { value: "grouped", label: "SPACE", tooltip: "Organize agents by space" },
      ],
      mode,
      p,
      t,
      mono,
      (next, cx) => {
        setShared(AMP_AGENTS_SORT_KEY, next);
        cx.notify();
      },
    );
    return v_flex().size_full().min_h(0).text_size(13).when(!narrow, (el) =>
        el.child(this.heading(t, p, this.agentsTitle(t, p, list), h_flex().items_center().gap(4)
          .child(this.button(t, p, "find-agent", "search", "Find a task or agent in all spaces",
            () => run("mod.open", { name: "ork-picker" })).accessibility_label("Find a task or agent in all spaces"))
          .child(sort)).mt(4)),
      ).when(!narrow && list.length === 0, (el) =>
        el.child(
          div().px(14).text_size(12).line_height("18px").text_color(t.dim)
            .tooltip("Older versions and agents inside tmux may not report it.")
            .child("Agents show up here once they report their status."),
        ),
      ).child(
        v_flex().id("sheet-agents").flex_1().min_h(0).pb(6).when(narrow, (el) => el.gap(2))
          .overflow_y_scrollbar().mode("hover").children(this.agents.rows(t, narrow, list)),
      ).when(narrow, (el) =>
        el.child(
          h_flex().h(28).flex_none().items_center().justify_center().child(
              div().id("sheet-agents-expand").text_color(t.dim)
                .hover((s) => s.text_color(t.foreground)).tooltip("Expand sidebar")
                .on_click(toggleSidebar).child("»"),
            ),
        ),
      );
  }

  render() {
    const t = theme();
    const { palette: p, mono } = publishAmpTheme(t, settings(), shared, setShared);
    if (this.menu) return this.menu.render(t).font_family(mono);
    const root = layout();
    const node = findNode(root, SIDEBAR.id);
    const width = node?.size?.px ?? DEFAULT_SIDEBAR_WIDTH;
    const narrow = !isExpandedWidth(width);
    if (this.part === "top") rememberWidth(root, node);
    let view;
    switch (this.part) {
      case "top": {
        view = this.top(t, p, narrow, herdrWindow()?.platform === "macos", width);
        break;
      }
      case "foot": {
        view = this.footer(t, p, narrow);
        break;
      }
      case "agents": {
        view = this.agents ? this.agentList(t, p, narrow) : div().size_full();
        break;
      }
      default: {
        view = this.spaces
          ? this.spaceList(t, p, narrow, herdrWindow()?.platform === "macos", width)
          : div().size_full();
        break;
      }
    }
    return view.font_family(mono);
  }
}
