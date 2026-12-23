// Derived from Herdr's sheet-side mod (Apache-2.0); changed.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import { layoutOptions, openOverlay, run, settings, shared, spaces } from "herdr";

import { AMP_TOKENS, ampMonoFont, resolveAmpPalette } from "./shared/amp-palette.js";
import { ampChevron, ampGrooves, applyListRow, applySectionBand } from "./shared/amp-ui.js";

export const RAIL_CELL = 32;
export const railCell = (el) => h_flex().flex_none().justify_center().child(el);

export const PALETTE = [
  ["ansi6", "Cyan"],
  ["ansi3", "Yellow"],
  ["ansi4", "Blue"],
  ["ansi5", "Magenta"],
  ["ansi2", "Green"],
  ["ansi1", "Red"],
];
export const DEFAULT_COLOR = PALETTE[0][0];
const STRONG = {
  ansi6: "#1b8a7e",
  ansi3: "#c8653a",
  ansi4: "#3f74d9",
  ansi5: "#7461e0",
  ansi2: "#2f8f55",
  ansi1: "#c24f84",
};

export const lettersOn = () => layoutOptions().space_marks === "letter";

const colorFill = (t, color) =>
  typeof color === "string" && /^#[0-9a-f]{6}$/iu.test(color)
    ? color
    : (t[color ?? DEFAULT_COLOR] ?? t[DEFAULT_COLOR]);

export const markFill = (t, color) =>
  (lettersOn() && STRONG[color ?? DEFAULT_COLOR]) || colorFill(t, color);

const luminance = (hex) => {
  const [r, g, b] = [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16) / 255)
    .map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

// Keep the whole leading emoji in the avatar (same rule in spaces and picker).
export const EMOJI = new RegExp(
  [
    "^(?:[#*0-9]\\uFE0F?\\u20E3|\\p{Regional_Indicator}{2}|",
    "(?:\\p{Emoji_Presentation}|(?=[\\u{1F000}-\\u{1FFFF}])\\p{Extended_Pictographic}|",
    "\\p{Extended_Pictographic}(?=\\uFE0F)|\\p{Emoji_Modifier_Base}(?=\\p{Emoji_Modifier}))",
    "\\uFE0F?[\\p{Emoji_Modifier}\\u{E0020}-\\u{E007F}]*",
    "(?:\\u200D\\p{Extended_Pictographic}\\uFE0F?\\p{Emoji_Modifier}?)*)",
    "(?![\\p{Grapheme_Extend}\\p{Emoji_Modifier}\\u200D])",
  ].join(""),
  "u",
);

export const letterMark = (name, fill, size, text) =>
  h_flex().size(size).flex_none().rounded(5).bg(fill).items_center().justify_center()
    .text_size(text).font_bold().text_color(
      /^#[0-9a-f]{6}$/iu.test(fill) && !Object.values(STRONG).includes(fill) && luminance(fill) > 0.18
        ? "#1b1b1b"
        : "#ffffff",
    ).child(EMOJI.exec(name)?.[0] ?? [...name][0]?.toUpperCase() ?? "?");

function glyph(status) {
  return status === "blocked" || status === "done" ? "●" : "·";
}

function tone(t, status) {
  return t[status] ?? t.unknown;
}

export function renderSpaceGitTail(g, tree, name, t) {
  const monoFont = ampMonoFont(settings(), shared);
  const raw = g.branch ?? "detached";
  const fullName = name.toLowerCase();
  const emoji = EMOJI.exec(name)?.[0];
  const label = emoji ? name.slice(emoji.length).trim().toLowerCase() : fullName;
  const same = (a) => {
    const text = a.toLowerCase();
    return text === fullName || text === label;
  };
  const branch = same(raw) || raw === "master" || raw === "main" ? "" : raw;
  const repo = tree || same(g.name) ? "" : g.name;
  const where = [repo, branch].filter(Boolean).join(" · ");
  let tail = h_flex().flex_auto().min_w(where ? 40 : 0).gap(4).justify_end().items_center()
    .text_size(9.5).text_color(t.dim).when(Boolean(where), (el) =>
      el.child(div().min_w(0).max_w(96).truncate().tooltip(where).child(where)),
    ).when(g.ahead > 0, (el) =>
      el.child(div().flex_none().font_medium().text_color(t.muted).child(`↑${g.ahead}`)),
    ).when(g.behind > 0, (el) =>
      el.child(div().flex_none().font_medium().text_color(t.muted).child(`↓${g.behind}`)),
    );
  if (monoFont) tail = tail.font_family(monoFont);
  return tail;
}

export function renderSpaceRow(listView, { w, i, g, tree }, t, fill, fromIndex, sp) {
  const p = resolveAmpPalette(t, settings(), shared);
  const monoFont = ampMonoFont(settings(), shared);
  const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
  const on = w.active;
  const emoji = EMOJI.exec(w.name)?.[0];
  const letters = lettersOn();
  return applyListRow(
    v_flex().id(`space-${w.id}`).h(tree ? 26 : 28).justify_center(),
    p,
    {
      active: on,
      hoverBg: t.hover,
      railColor: on ? t.accent : null,
      px: AMP_TOKENS.row.pxSide,
      divided: false,
    },
  ).cursor_pointer()
    .when(listView.pressed === w.id && listView.over !== w.id, (el) => el.opacity(0.5))
    .when(listView.pressed !== null && listView.over === w.id && listView.pressed !== w.id, (el) =>
      el.child(
        div().absolute().left(0).right(0).h(2).bg(t.accent)
          .when(fromIndex < i, (line) => line.bottom(0))
          .when(fromIndex > i, (line) => line.top(0)),
      ),
    ).on_mouse_down("left", () => {
      listView.pressed = w.id;
      listView.over = w.id;
    }).on_mouse_move((_e, cx) => {
      if (listView.pressed === null) return;
      const source = sp.find((s) => s.id === listView.pressed);
      const over = source && (source.machine ?? null) === (w.machine ?? null) ? w.id : null;
      if (listView.over !== over) {
        listView.over = over;
        cx.notify();
      }
    }).on_mouse_up("left", (_e, cx) => {
      const from = listView.pressed;
      const over = listView.over;
      listView.pressed = null;
      listView.over = null;
      if (from !== null && over === w.id && from !== w.id) {
        const index = spaces().findIndex((s) => s.id === w.id);
        if (index !== -1) run("space.move", { id: from, index: index + 1 });
      } else if (from === w.id) run("space.select", { id: w.id });
      cx.notify();
    }).on_mouse_down("right", () => listView.menu(w)).child(
      h_flex().gap(6).items_center().when(Boolean(tree), (el) =>
          el.pl(18)
            .child(svg("mods/workspace-chrome/branch.svg").size(11.5).flex_none().text_color(t.dim)),
        ).when(!tree && letters, (el) => el.child(letterMark(w.name, fill, 15, 9)))
        .when(!tree && !letters, (el) =>
          el.child(
            h_flex().w(14).flex_none().items_center().justify_center().child(
                emoji
                  ? div().text_size(12.5).child(emoji)
                  : div().size(7.5).rounded(1.5).bg(fill).opacity(on ? 1 : 0.85),
              ),
          ),
        ).child(
          etched(
            div().flex_initial().min_w(64).truncate().tooltip(w.name).text_size(11)
              .when(on, (el) => el.font_bold().text_color(t.foreground))
              .when(!on, (el) => el.font_medium().text_color(t.muted))
              .child(emoji && !tree ? w.name.slice(emoji.length).trimStart() : w.name),
          ),
        ).child(g ? renderSpaceGitTail(g, tree, w.name, t) : div().flex_1()),
    );
}

export function renderCompactSpaceRow(listView, { w }, t, fill) {
  const p = resolveAmpPalette(t, settings(), shared);
  const emoji = EMOJI.exec(w.name)?.[0];
  return railCell(
    h_flex().id(`space-${w.id}`).relative().w(RAIL_CELL).h(26).rounded(2).justify_center()
      .items_center()
      .when(w.active, (el) => el.bg(p.rowActiveBg).border_1().border_color(p.rowActiveBorder))
      .when(!w.active, (el) => el.hover((s) => s.bg(t.hover)))
      .on_click(() => run("space.select", { id: w.id }))
      .on_mouse_down("right", () => listView.menu(w)).tooltip(w.name).child(
        lettersOn()
          ? letterMark(w.name, fill, 18, 10.5)
          : emoji
            ? div().text_size(14).child(emoji)
            : div().size(12).rounded(4).bg(fill).opacity(w.active ? 1 : 0.75),
      ).child(
        div().absolute().right(2).text_size(10).text_color(tone(t, w.status))
          .child(glyph(w.status)),
      ),
  );
}

export function renderMachineSection(listView, ctx) {
  const { collapsed, draw, loading, loadingRow, m, mine, t } = ctx;
  const repair = listView.reconnecting[m];
  const machine = listView.machines.find((k) => k.name === m) ?? repair?.machine;
  const connected = !m || machine?.state === "connected";
  const rebuilt = listView.rebuilt(machine) || Boolean(repair);
  const login = machine?.state === "needs_login" ? `hc machine login ${m}` : null;
  const folded = listView.folded.has(m);
  const p = resolveAmpPalette(t, settings(), shared);
  const monoFont = ampMonoFont(settings(), shared);
  const etched = (el) => (monoFont ? el.font_family(monoFont) : el);
  const hostIcon = svg(`mods/workspace-chrome/${m ? "server" : "monitor"}.svg`).size(12)
    .flex_none();
  const badge = div().absolute().right(-3).bottom(-2).size(6).rounded(3).border_1()
    .border_color(t.chrome).bg(connected ? t.ansi2 : t.dim);
  const headBase = h_flex().id(`machine-${m ?? "local"}`).mt(m ? 8 : 0);
  const head = (
    collapsed
      ? headBase.h(AMP_TOKENS.header.groupHeight).flex_none().px(0).gap(6).items_center().mt(4)
          .w(RAIL_CELL).justify_center().rounded(AMP_TOKENS.radius.md).cursor_pointer()
          .hover((s) => s.bg(t.hover)).tooltip(
            login
              ? `${m} needs a login: run ${login}. Click for Copy.`
              : m
                ? `${m} · ${connected ? "connected" : (machine?.state ?? "asleep").replaceAll("_", " ")}`
                : "This computer",
          )
      : applySectionBand(headBase, p, { px: AMP_TOKENS.gutter.side, interactive: true })
  ).text_size(AMP_TOKENS.type.badge).font_semibold()
    .text_color(connected ? p.sectionLabel : t.dim).on_click((_e, cx) => {
      if (collapsed && login) {
        run("app.settings", { section: "machines" });
        return;
      }
      if (folded) listView.folded.delete(m);
      else listView.folded.add(m);
      listView.saveFolded();
      cx.notify();
    }).when(machine?.keeps_running_after_logout === false, (el) =>
      el.child(
        div().id(`machine-logout-${m}`).flex_none().text_color(t.blocked)
          .tooltip("Agents stop when you disconnect. Click for the fix.").on_click((_e, cx) => {
            cx.stop_propagation();
            openOverlay({ mod: "machine-add", kind: "dialog", width: 560 });
          }).child("⚠"),
      ),
    ).when(!collapsed, (el) =>
      el.child(
        ampChevron(
          `space-host-chevron-${m ?? "local"}`,
          !folded,
          t.dim,
          10.5,
          settings().reduce_motion === true,
        ),
      ),
    ).when(!collapsed, (el) => el.child(div().flex_none().text_color(t.dim).child(hostIcon)))
    .when(collapsed, (el) =>
      el.child(div().relative().flex_none().child(hostIcon).when(Boolean(m), (inner) => inner.child(badge))),
    ).when(!collapsed, (el) =>
      el
        .child(etched(div().flex_none().truncate().child((m ? m : "THIS COMPUTER").toUpperCase())))
        .child(ampGrooves(p, 2, 6)).when(!connected && !rebuilt && !login, (inner) =>
          inner.child(
            etched(
              div().flex_none().text_size(9).text_color(t.dim)
                .child((machine?.state ?? "asleep").replaceAll("_", " ").toUpperCase()),
            ),
          ),
        ).when(rebuilt, (inner) =>
          inner.child(
            h_flex().flex_none().gap(3).items_center()
              .child(div().max_w(140).truncate().child(repair?.error || "rebuilt ·")).child(
                etched(
                  div().id(`machine-connect-${m}`)
                    .text_color(repair?.error ? t.blocked : t.muted)
                    .hover((s) => s.text_color(t.foreground)).tooltip(
                      repair?.error ||
                        "This machine was rebuilt or replaced. Click to connect to the new one.",
                    ).on_click((_e, cx) => {
                      cx.stop_propagation();
                      listView.reconnect(machine, cx);
                    }).child(repair?.busy ? "CONNECTING…" : "CONNECT"),
                ),
              ),
          ),
        ).when(connected, (inner) =>
          inner.child(
            h_flex().id(`machine-add-${m ?? "local"}`).size(16).flex_none().items_center()
              .justify_center().rounded(2).text_color(t.dim)
              .hover((s) => s.bg(t.hover).text_color(t.foreground))
              .tooltip(`New space on ${m ?? "this computer"}`).on_click((_e, cx) => {
                cx.stop_propagation();
                run("space.new", { machine: m ?? "" });
              }).child(svg("mods/workspace-chrome/plus.svg").size(10)),
          ),
        ).child(div().size(4.5).rounded_full().flex_none().bg(connected ? t.ansi2 : p.ledOff)),
    );

  const empty = h_flex().id(`machine-new-${m ?? "local"}`).h(28).flex_none()
    .px(collapsed ? 0 : 8).gap(7).items_center().rounded(2).font_family(monoFont)
    .text_size(10.5).text_color(t.dim).hover((s) => s.bg(t.hover).text_color(t.foreground))
    .on_click(() => run("space.new", { machine: m ?? "" })).when(collapsed, (el) =>
      el.w(RAIL_CELL).rounded(2).justify_center()
        .tooltip(`New space on ${m ?? "this computer"}`).child(
          h_flex().size(18).rounded(2).border_1().border_color(t.dim).items_center()
            .justify_center().child(svg("mods/workspace-chrome/plus.svg").size(10)),
        ),
    ).when(!collapsed, (el) =>
      el.child(svg("mods/workspace-chrome/plus.svg").size(11)).child("NEW SPACE"),
    );

  if (!collapsed && rebuilt) return { items: [head], activeOffset: -1 };
  const cell = collapsed ? railCell : (el) => el;
  const guidance =
    !collapsed && login
      ? [
          v_flex().px(16).pb(6).gap(3).flex_none()
            .child(div().text_size(11).text_color(t.blocked).child("needs a login: run")).child(
              h_flex().gap(5).items_center().child(
                  div().flex_1().min_w(0).truncate().tooltip(login).text_size(11)
                    .text_color(t.muted).child(login),
                ).child(
                  div().id(`machine-login-copy-${m}`).flex_none().px(5).py(2).rounded(4)
                    .text_size(11).text_color(t.foreground).bg(t.raised).cursor_pointer()
                    .hover((s) => s.bg(t.hover)).on_click((_e, cx) => {
                      cx.stop_propagation();
                      cx.write_to_clipboard(login);
                      listView.copiedLogin = login;
                      cx.notify();
                    }).child(listView.copiedLogin === login ? "Copied" : "Copy"),
                ),
            ),
        ]
      : [];
  const emptyRow = collapsed ? cell(empty) : div().w_full().px(8).flex_none().child(empty);
  const items = [
    cell(head),
    ...guidance,
    ...(folded ? [] : mine.length ? mine.map(draw) : [loading(m) ? loadingRow(m) : emptyRow]),
  ];
  const first = folded ? -1 : mine.findIndex((r) => r.w.active);
  const activeOffset = first >= 0 ? 1 + guidance.length + first : -1;
  return { items, activeOffset };
}
