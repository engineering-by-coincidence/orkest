// Pure user-entered prepaid API wallet balance helpers (OpenAI API and Gemini API).
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

export const API_WALLETS = Object.freeze([
  Object.freeze({
    id: "openai",
    label: "OpenAI API",
    url: "https://platform.openai.com/settings/organization/billing/overview",
  }),
  Object.freeze({
    id: "gemini",
    label: "Gemini API",
    url: "https://aistudio.google.com/billing",
  }),
]);

const CURRENCY_SYMBOLS = Object.freeze({ $: "USD", "€": "EUR", "£": "GBP" });

export function parseBalanceReading(value, selectedCurrency = "USD") {
  const match = /^(?:([A-Z]{3})\s+|([$€£]))?(-?\d{1,12}(?:\.\d{1,4})?)(?:\s+([A-Z]{3}))?$/u.exec(
    String(value ?? "").trim().toUpperCase(),
  );
  if (!match) return null;
  const [, prefix, symbol, amount, suffix] = match;
  if ((prefix && suffix) || (symbol && symbol !== "$" && suffix)) return null;
  const currency =
    prefix ||
    suffix ||
    (symbol === "$" ? selectedCurrency : CURRENCY_SYMBOLS[symbol]) ||
    selectedCurrency;
  return `${currency} ${amount}`;
}

// Old desktop readings may only have a date. A later explicit clear must
// also win over a command-line reading on the next poll.
export function latestBalance(local, external) {
  const externalTime = Date.parse(external?.at);
  if (!Number.isFinite(externalTime) || !parseBalanceReading(String(external?.amount ?? ""))) {
    return local;
  }
  const localTime = Date.parse(local?.at || local?.date);
  return localTime >= externalTime ? local : external;
}

export function balanceEditor(reading) {
  const normalized = parseBalanceReading(String(reading?.amount ?? ""));
  const [currency, amount] = normalized?.split(" ") || ["USD", ""];
  return { currency, amount };
}

export function newestAccountReadMs(payload) {
  let newest = 0;
  for (const acc of Array.isArray(payload?.accounts) ? payload.accounts : []) {
    const sec = acc?.read;
    const ms = typeof sec === "number" && Number.isFinite(sec) && sec > 0 ? sec * 1000 : 0;
    if (ms > newest) newest = ms;
  }
  return newest;
}

export function walletBalance(reading) {
  const amount = parseBalanceReading(String(reading?.amount ?? ""));
  if (!amount) return null;
  const date =
    typeof reading?.date === "string" && reading.date.trim()
      ? reading.date.trim()
      : typeof reading?.at === "string"
        ? reading.at.slice(0, 10)
        : "";
  return { amount, status: "Manual", detail: date };
}
