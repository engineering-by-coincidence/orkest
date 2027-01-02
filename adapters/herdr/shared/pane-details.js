// Herdr provides one native header per pane. It owns the title and measures each split.
// The status row below the terminal area shares that space in proportion to the measured widths.
import { h_flex } from "gpui-base";
import { div } from "gpui-kit";
import { focused, layoutOptions, panes, settings, setShared, shared, spaces, theme } from "herdr";

const WIDTHS = "ork.paneWidths";
const LEFTS = "ork.paneLefts";

// Size events omit position. A passive pointer event supplies the painted
// column even when a swap did not change the header width.
export function locatePane(id, x) {
  const last = shared(LEFTS) || {};
  if (last[id] === x) return;
  const next = {};
  for (const p of panes()) {
    if (p.pane === id && p.zoomed) return;
    if (last[p.pane] != null) next[p.pane] = last[p.pane];
  }
  next[id] = x;
  setShared(LEFTS, next);
}

export function measurePane(id, width) {
  const size = Math.round(width);
  const last = shared(WIDTHS) || {};
  if (!(size > 0) || last[id] === size) return;
  const all = panes();
  // A zoomed header spans the whole tab. Keep its last split width for unzoom.
  const source = all.find((p) => p.pane === id);
  if (!source || all.some((p) => p.tab === source.tab && p.zoomed)) return;
  const next = {};
  for (const { pane } of all) if (last[pane]) next[pane] = last[pane];
  next[id] = size;
  setShared(WIDTHS, next);
}

// Each frame adds a pixel on either side. A vertical stack occupies one
// column, so share its weight among its bars instead of widening the row.
// Equal widths alone are insufficient: require a fit to the entire row.
function weights(visible, sizes, width, gap) {
  const zoom = Number(settings().zoom) || 1;
  const widths = visible.map(({ pane }) => sizes[pane]);
  if (!widths.every(w => w > 0)) return widths.map(() => 1);
  if (!width) return widths;
  const framed = widths.map(w => w / zoom + 2);
  const available = width / zoom;
  const total = framed.reduce((sum, w) => sum + w + gap, -gap);
  const tolerance = visible.length + 1;
  if (total <= available + tolerance) return framed;
  const lefts = shared(LEFTS) || {};
  const positions = visible.map(p => lefts[p.pane]);
  // The first render can precede pointer movement. Use exact width runs
  // only when their combined width also matches the measured row.
  if (positions.every(Number.isFinite)) {
    const placed = shareColumns(framed, positions, available, gap, tolerance);
    if (placed) return placed;
  }
  return shareColumns(framed, widths, available, gap, tolerance) || framed;
}

function shareColumns(framed, keys, width, gap, tolerance) {
  const groups = [];
  for (const [index, w] of framed.entries()) {
    const last = groups[groups.length - 1];
    if (last && last.key === keys[index] && Math.abs(last.width - w) <= 1) last.count++;
    else groups.push({ key: keys[index], width: w, count: 1 });
  }
  const combined = groups.reduce((sum, g) => sum + g.width + gap, -gap);
  if (Math.abs(combined - width) > tolerance) return null;
  return groups.flatMap(({ width: w, count }) => Array(count).fill(Math.max(1, (w + gap) / count - gap)));
}

export function renderDetails(view, Pane, cx) {
  const children = view.details;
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
  const gap = Number(layoutOptions().pane_gaps) || 1;
  const grow = weights(visible, sizes, view.rowWidth, gap);
  return h_flex().id("pane-details-row").size_full().gap(gap).bg(theme().border)
    .on_size_change(({ width }, sizeCx) => {
      if (view.rowWidth === width) return;
      view.rowWidth = width;
      sizeCx.notify();
    }).children(visible.map(({ pane }, index) => {
      if (!children.has(pane)) children.set(pane, new Pane({ forPane: pane }));
      return div().id("detail-" + pane).min_w(0).h_full().overflow_hidden()
        .flex_basis(0).flex_grow(grow[index]).child(children.get(pane).render(cx));
    }));
}
