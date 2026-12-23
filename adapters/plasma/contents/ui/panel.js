// Panel command builder, single-flight poll queue and summary/tooltip text for Plasma 6.
// Compatible with both Qt 6 QJSEngine and Node.js CommonJS tests.

function shellQuote(value) {
    return "'" + String(value).replace(/'/g, "'\\''") + "'";
}

function buildCommand(orkPath, mode) {
    const base = shellQuote(orkPath || "ork") + " quota --json";
    if (mode === "cached") {
        return base + " --cached";
    }
    if (mode === "refresh") {
        return base + " --refresh";
    }
    return base;
}

function modeRank(mode) {
    if (mode === "refresh") {
        return 2;
    }
    if (mode === "due") {
        return 1;
    }
    return 0;
}

function nextQueuedMode(queued, incoming) {
    if (!queued || modeRank(incoming) > modeRank(queued)) {
        return incoming;
    }
    return queued;
}

function shouldRefreshOnOpen(lastDueSec, accounts, nowSec, intervalSec) {
    if (!lastDueSec || nowSec - lastDueSec >= intervalSec) {
        return true;
    }
    if (nowSec - lastDueSec < 60) {
        return false;
    }
    const readTimes = (accounts || []).map((account) => account.read).filter(Boolean);
    if (readTimes.length === 0) {
        return true;
    }
    return nowSec - Math.min(...readTimes) >= intervalSec;
}

function panelSummary(accounts, vertical) {
    if (!accounts || accounts.length === 0) {
        return "Ork Quota";
    }
    return accounts.map((account) => account.short + " " + account.reading).join(vertical ? "\n" : " · ");
}

function hoverDetails(accounts) {
    if (!accounts || accounts.length === 0) {
        return "No quota readings yet";
    }
    return accounts
        .map((account) => {
            const windowText = account.windows
                .map((win) => {
                    const isOut = win.exhausted || Boolean(win.blockedBy);
                    return win.label + " " + (isOut ? "used up" : Math.floor(win.remainingPct) + "%");
                })
                .join(", ");
            const parts = [windowText, account.credits ? account.credits.text : ""].filter(Boolean);
            const body = parts.join(" · ") || account.problem || "Unavailable";
            return account.label + ": " + body + (account.stale && parts.length > 0 ? " (stale)" : "");
        })
        .join("\n");
}

if (typeof module === "object" && module !== null) {
    module.exports = { buildCommand, hoverDetails, nextQueuedMode, panelSummary, shellQuote, shouldRefreshOnOpen };
}
