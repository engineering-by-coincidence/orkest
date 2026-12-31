// Reads the end of the screen of the session that is selected in a panel.
import { hc, terminalRows } from "herdr";
import { formatTerminalRows } from "./model.js";

export async function refreshSelectedScreen(view, cx) {
  const row = view.inboxSelection(view.inbox());
  if (!row?.terminal || !view.showScreen || view.screenLoading) return;
  const request = ++view.screenRequest;
  view.screenTerminal = row.terminal;
  view.screenLoading = true;
  cx.notify();
  try {
    let direct = terminalRows(row.terminal, 0, 128);
    if (direct?.total > 128) direct = terminalRows(row.terminal, direct.total - 128, 128);
    const result = direct ? null : await hc(["read", "--lines", "40", row.terminal]);
    if (request !== view.screenRequest || view.isDisposed) return;
    if (!direct && result?.code !== 0) throw new Error("Read failed");
    const output = result?.stdout?.trimEnd();
    view.screenLines = output ? output.split("\n").slice(-24) : formatTerminalRows(direct, 24);
    view.screenError = false;
  } catch {
    if (request !== view.screenRequest || view.isDisposed) return;
    view.screenLines = [];
    view.screenError = true;
  } finally {
    if (request === view.screenRequest && !view.isDisposed) {
      view.screenLoading = false;
      cx.notify();
    }
  }
}
