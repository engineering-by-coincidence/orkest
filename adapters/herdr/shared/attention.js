import { div } from "gpui-kit";
import { settings } from "herdr";

// Animate the light behind the label, keeping the text at full contrast.
export function attentionGlow(color, radius) {
  const light = div().absolute().top(0).left(0).right(0).bottom(0).rounded(radius).bg(color);
  return settings().reduce_motion ? light.opacity(0.13)
    : light.loop("opacity", { from: 0.06, to: 0.22, period: 2400, easing: "ease-in-out" });
}
