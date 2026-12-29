// Keep the meter legible without relying on hue or on a particular icon font.
import { h_flex } from "gpui-base";
import { div } from "gpui-kit";

export function effortIcon(level, label, ink) {
  const ring = () => div().size(8).rounded_full().border_1().border_color(ink);
  if (label === "none") return ring();
  if (label === "persistent") {
    return h_flex().items_center().child(ring()).child(ring());
  }
  if (!level) return null;
  return h_flex().flex_none().items_end().gap(1).h(12).children(
    [3, 4.5, 6, 7.5, 9, 10.5, 12].map((height, index) =>
      div().w(1.5).h(height).rounded(0.5).bg(index < level ? ink : `${ink}38`),
    ),
  );
}
