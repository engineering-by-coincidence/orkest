// Composable GPUI Winamp styling units shared across `ork-amp*` mods:
// brushed metal gradients, VFD glass wells, 2-tone bevels, grooves, badges, and switches.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { Background, div, PathBuilder, svg } from "gpui-kit";

import { AMP_TOKENS } from "./amp-palette.js";

export const AMP_FULL_RECT = PathBuilder.fill()
  .move_to("0%", "0%").line_to("100%", "0%").line_to("100%", "100%").line_to("0%", "100%")
  .close().build();

export function ampPaintPath(path, background) {
  const winObj = globalThis.window;
  return winObj?.paint_path ? winObj.paint_path(path, background) : div();
}

export function ampBrushedBg(top, bottom) {
  return ampPaintPath(AMP_FULL_RECT, Background.linear_gradient(180, top, bottom)).absolute()
    .top(0).left(0).size_full();
}

export function ampVfdGlassBg(p, { cell = false } = {}) {
  return div().absolute().top(0).left(0).size_full()
    .child(ampBrushedBg(cell ? p.vfdCellTop : p.vfdGlassTop, cell ? p.vfdCellBot : p.vfdGlassBot))
    .child(div().absolute().top(0).left(0).right(0).h(1).bg(p.vfdGlassSheen))
    .child(div().absolute().bottom(0).left(0).right(0).h(1).bg(p.vfdGlassWarmGlow));
}

// Directional 2-tone Winamp bevel overlays (top-left light source; inverts when pressed/inset).
export function ampExtrudedBevel(p, { isPressed = false } = {}) {
  const hi = isPressed ? p.rowBevelDark : p.rowBevelLight;
  const lo = isPressed ? p.rowBevelLight : p.rowBevelDark;
  return div().absolute().top(0).left(0).size_full().child(
      div().absolute().top(0).left(0).right(0).h(1).bg(hi).opacity(isPressed ? 0.65 : 0.42),
    ).child(
      div().absolute().top(0).bottom(0).left(0).w(1).bg(hi).opacity(isPressed ? 0.5 : 0.3),
    ).child(
      div().absolute().bottom(0).left(0).right(0).h(1).bg(lo).opacity(isPressed ? 0.35 : 0.72),
    ).child(
      div().absolute().top(0).bottom(0).right(0).w(1).bg(lo).opacity(isPressed ? 0.25 : 0.55),
    );
}

export function ampGrooves(p, mx = 8, minW = 10) {
  return v_flex().flex_1().min_w(minW).mx(mx).gap(AMP_TOKENS.header.grooveGap).justify_center()
    .child(div().w_full().h(1).bg(p.grooveHiIdle))
    .child(div().w_full().h(1).bg(p.grooveLoIdle));
}

export function ampCountBadge(text, color, p, mono) {
  let el = div().flex_none().px(AMP_TOKENS.badge.px).rounded(AMP_TOKENS.radius.sm).bg(p.countBg)
    .border_1().border_color(p.countBorder).text_size(AMP_TOKENS.type.badge).font_semibold()
    .text_color(color).child(String(text));
  if (mono) el = el.font_family(mono);
  return el;
}

export function ampChevron(id, open, color, size = 11, isReducedMotion = false) {
  if (isReducedMotion) {
    return svg(
      open ? "mods/workspace-chrome/chevron-down.svg" : "mods/workspace-chrome/chevron-right.svg",
    ).size(size).flex_none().text_color(color);
  }
  const opts = { duration: AMP_TOKENS.motion.fast, easing: AMP_TOKENS.motion.easingInOut };
  return div().relative().size(size).flex_none().child(
      svg("mods/workspace-chrome/chevron-right.svg").id(`${id}-closed`).absolute().top(0)
        .left(0).size(size).text_color(color).opacity(open ? 0 : 1).transition("opacity", opts),
    ).child(
      svg("mods/workspace-chrome/chevron-down.svg").id(`${id}-open`).absolute().top(0).left(0)
        .size(size).text_color(color).opacity(open ? 1 : 0).transition("opacity", opts),
    );
}

export function ampAnimatedDrawer(
  id,
  height,
  open,
  isReducedMotion = false,
  duration = AMP_TOKENS.motion.normal,
) {
  let el = v_flex().id(id).w_full().flex_none().overflow_hidden().opacity(open ? 1 : 0);
  if (height != null) el = el.h(height);
  if (!isReducedMotion) {
    el = el.transition("height", { duration, easing: AMP_TOKENS.motion.easingInOut })
      .transition("opacity", { duration, easing: AMP_TOKENS.motion.easing });
  }
  return el;
}

export function ampSegmentedSwitch(id, options, value, p, t, mono, onSelect) {
  return h_flex().id(id).flex_none().h(20).p(1.5).gap(1).items_center()
    .rounded(AMP_TOKENS.radius.md).bg(p.countBg).border_1().border_color(p.switchBorder)
    .children(
      options.map((opt) => {
        const isActive = opt.value === value;
        let btn = h_flex().id(`${id}-${opt.value}`).relative().overflow_hidden().flex_none()
          .h_full().px(5).items_center().justify_center().rounded(AMP_TOKENS.radius.sm)
          .text_size(AMP_TOKENS.type.micro).font_semibold().cursor_pointer()
          .tooltip(opt.tooltip || opt.label)
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click((_e, cx) => {
            cx.stop_propagation();
            if (!isActive) onSelect(opt.value, cx);
          }).when(isActive, (el) => el.child(ampExtrudedBevel(p))).child(opt.label);
        if (mono) btn = btn.font_family(mono);
        return isActive
          ? btn.bg(p.switchBg).text_color(t.accent).border_1().border_color(p.rowActiveBorder)
          : btn.text_color(t.dim).hover((s) => s.bg(t.hover).text_color(t.foreground));
      }),
    );
}

export function ampStatusChip(
  p,
  mono,
  { label, color, bg = null, borderColor = null, indicator = null, tooltip = "" },
) {
  let el = h_flex().flex_none().h(17).px(bg ? 5 : 2).gap(4).items_center()
    .rounded(AMP_TOKENS.radius.md).text_size(AMP_TOKENS.type.micro).font_semibold()
    .text_color(color);
  if (mono) el = el.font_family(mono);
  if (bg) el = el.bg(bg);
  if (borderColor) el = el.border_1().border_color(borderColor);
  if (tooltip) el = el.tooltip(tooltip);
  if (indicator) el = el.child(indicator);
  if (label) el = el.child(label);
  return el;
}

// The lines of a tree to the left of one row, over its whole height, with a branch to the row at `y`.
export function ampTreeLines(lines, left, color, y, step = 13) {
  const box = div().absolute().top(0).bottom(0).left(left).w(lines.length * step);
  for (const [i, line] of lines.entries()) {
    const at = () => div().absolute().left(i * step);
    if (line === "│" || line === "├") box.child(at().top(0).bottom(0).w(1.5).bg(color));
    if (line !== "├" && line !== "└") continue;
    const top = line === "├" ? y - 6 : 0;
    box.child(at().top(top).w(9).h(y - top).border_l(1.5).border_b(1.5).rounded_bl(5).border_color(color));
  }
  return box;
}

export function applySectionBand(el, p, { px = AMP_TOKENS.gutter.side, interactive = true } = {}) {
  let styled = el.w_full().flex_none().h(AMP_TOKENS.header.groupHeight).px(px)
    .gap(AMP_TOKENS.gap.section).items_center().bg(p.groupHeaderBg).border_t_1().border_b_1()
    .border_color(p.groupHeaderBorder);
  if (interactive) {
    styled = styled.cursor_pointer()
      .hover((s) => s.bg(p.groupHeaderHoverBg).border_color(p.rowHoverBorder));
  }
  return styled;
}

export function applyListRow(
  el,
  p,
  {
    active = false,
    highlighted = false,
    bg = "#00000000",
    hoverBg = null,
    railColor = null,
    px = null,
    divided = true,
  } = {},
) {
  let styled = el.relative().w_full().flex_none();
  if (px != null) styled = styled.px(px);
  if (active || highlighted) {
    styled = styled.bg(active ? p.rowSelectedBg : p.cardActiveBg).border_t_1().border_b_1()
      .border_color(p.rowActiveBorder);
  } else {
    styled = styled.bg(bg);
    if (divided) styled = styled.border_b_1().border_color(p.rowSubtleBorder);
    if (hoverBg) styled = styled.hover((s) => s.bg(hoverBg));
  }
  if (railColor) {
    styled = styled.child(
      div().absolute().left(0).top(0).bottom(0).w(AMP_TOKENS.row.railWidth).bg(railColor),
    );
  }
  return styled;
}

export function ampLedPip(color, pulsing = false, size = 4.5, minOpacity = 0.32) {
  let core = div().size(size).flex_none().rounded_full().bg(color);
  if (pulsing) {
    core = core.loop("opacity", {
      from: minOpacity,
      to: 1,
      period: 900,
      easing: "ease-in-out",
    });
  }
  return core;
}

export function ampMiniStreamEq(id, colors) {
  const bars = [
    { min: 2.5, max: 8, period: 420, color: colors[0] },
    { min: 3.5, max: 10, period: 540, color: colors[1] },
    { min: 2.5, max: 9, period: 470, color: colors[2] },
  ];
  return h_flex().items_end().gap(1.5).h(10).flex_none().tooltip("Actively streaming output")
    .children(
      bars.map((bar, idx) =>
        div().id(`${id}-eq-${idx}`).w(2).h(bar.max).rounded(0.5).bg(bar.color).loop("height", {
            from: bar.min,
            to: bar.max,
            period: bar.period,
            easing: "ease-in-out",
          }),
      ),
    );
}
