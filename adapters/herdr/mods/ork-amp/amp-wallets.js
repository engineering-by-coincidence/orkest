// Manual prepaid API wallet VFD editor row and billing dashboard shortcuts for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";

import {
  ampPal,
  control,
  etched,
  renderInput,
  renderQuietButton,
} from "./amp-widgets.js";
import { BALANCE_KEY_PREFIX } from "./shared/controller.js";
import { balanceEditor, walletBalance } from "./shared/quota.js";

export { globalUsageColumns, renderUsageToggle } from "./amp-eq-tray.js";

export function renderApiWallet(view, wallet, t) {
  const p = ampPal(t);
  const key = `${BALANCE_KEY_PREFIX}${wallet.id}`;
  const reading = view.walletReading(wallet.id);
  const balance = walletBalance(reading);
  const isEditing = view.editingWallet === key;
  const action = balance ? "EDIT" : "SET";

  return v_flex().w_full().flex_none().px(10).py(6).gap(3).border_b_1()
    .border_color(p.lcdDivider).child(
      h_flex().w_full().items_center().justify_between().gap(6).child(
          control(`billing-${wallet.id}`, t).flex().items_center().h(18).rounded(1.5)
            .accessibility_label("Open " + wallet.label + " billing dashboard").text_size(10)
            .font_bold().text_color(p.lcdInkFocus).tooltip("Open billing dashboard")
            .hover((el) => el.text_color(p.lcdPeak))
            .on_click((_event, cx) => cx.open_url(wallet.url))
            .child(`${wallet.label.toUpperCase()} ↗`),
        ).child(
          h_flex().gap(8).items_center().when(!isEditing && !balance, (el) =>
              el.child(
                etched(
                  div().text_size(9).text_color(p.lcdUnitIdle)
                    .tooltip("API keys cannot read your balance. Open billing to check it.")
                    .child("NOT SET"),
                ),
              ),
            ).when(!isEditing && Boolean(balance), (el) =>
              el.child(
                etched(
                  div().text_size(10.5).font_bold().text_color(p.lcdInkFocus)
                    .child(balance.amount),
                ),
              ),
            ).child(
              control(`edit-${wallet.id}`, t).h(18).px(6).flex().items_center().rounded(1.5)
                .border_1().border_color(p.vfdCellBorder).text_size(8.5).font_semibold()
                .text_color(p.lcdUnitFocus)
                .hover((s) => s.border_color(p.vfdCellHoverBorder).text_color(p.lcdInkFocus))
                .on_click((_ev, cx) => {
                  view.editingWallet = isEditing ? null : key;
                  const editor = balanceEditor(reading);
                  view.balanceCurrency = editor.currency;
                  view.balanceInput.set_value(editor.amount);
                  if (!isEditing) view.balanceInput.focus();
                  cx.notify();
                }).child(etched(div().child(isEditing ? "CANCEL" : action))),
            ),
        ),
    ).when(wallet.id === "gemini", (row) =>
      row.child(
        etched(div().text_size(8.5).text_color(p.lcdUnitIdle).child("PREPAID + ELIGIBLE CREDITS")),
      ),
    ).when(isEditing, (row) =>
      row.child(
        h_flex().w_full().gap(6).items_center().children(
            [...new Set(["USD", "CAD", view.balanceCurrency])].map((currency) =>
              renderQuietButton(
                `currency-${wallet.id}-${currency}`,
                currency,
                t,
                (_event, cx) => {
                  view.balanceCurrency = currency;
                  view.balanceInput.focus();
                  cx.notify();
                },
                { primary: view.balanceCurrency === currency },
              ).h(22),
            ),
          ).child(renderInput(view, view.balanceInput, t)).child(
            renderQuietButton("save-balance", "SAVE", t, (_ev, cx) =>
              view.saveBalance(cx),
            ).h(22),
          ),
      ),
    ).when(!isEditing && Boolean(balance), (row) =>
      row.child(
        etched(
          div()
            .text_size(9)
            .text_color(p.lcdUnitFocus)
            .child([balance.status, balance.detail].filter(Boolean).join(" · ").toUpperCase()),
        ),
      ),
    );
}
