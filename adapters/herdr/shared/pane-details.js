// Herdr provides one native header per pane. It owns the title and measures each split.
// The status row below the terminal area shares that space in proportion to the measured widths.
import { h_flex } from "gpui-base";
import { div } from "gpui-kit";
import { focused, panes, setShared, shared, spaces, theme } from "herdr";

const WIDTHS = "ork.paneWidths";

export function measurePane(id, width) {
  const size = Math.round(width);
  const last = shared(WIDTHS) || {};
  if (size <= 0 || last[id] === size) return;
  const next = {};
  for (const { pane } of panes()) if (last[pane]) next[pane] = last[pane];
  next[id] = size;
  setShared(WIDTHS, next);
}

export function renderDetails(children, Pane, cx) {
  const tab = focused()?.tab || spaces().find((s) => s.active)?.tabs.find((t) => t.active)?.id;
  const members = panes().filter((p) => p.tab === tab);
  const zoom = members.find((p) => p.zoomed);
  const visible = zoom ? [zoom] : members;
  for (const [id, child] of children) {
    if (visible.some((p) => p.pane === id)) continue;
    child.close();
    children.delete(id);
  }
  const sizes = shared(WIDTHS) || {};
  const measured = visible.every((p) => sizes[p.pane] > 0);
  return h_flex().size_full().gap(1).bg(theme().border).children(visible.map(({ pane }) => {
    if (!children.has(pane)) children.set(pane, new Pane({ forPane: pane }));
    return div().id("detail-" + pane).min_w(0).h_full().overflow_hidden()
      .flex_basis(0).flex_grow(measured ? sizes[pane] : 1).child(children.get(pane).render(cx));
  }));
}
