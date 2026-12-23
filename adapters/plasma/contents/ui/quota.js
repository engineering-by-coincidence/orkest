// Pure quota report normalization, credit formatting and 5-tier pool ranking for Plasma 6.
// Compatible with both Qt 6 QJSEngine and Node.js CommonJS tests.

function levelFor(pct, awaiting) {
    if (pct <= 0.5) {
        return awaiting ? "awaiting" : "out";
    }
    if (pct < 20) {
        return "low";
    }
    return pct < 50 ? "mid" : "ok";
}

function profileSuffix(name, prefix, accountPath, dotPrefix) {
    if (name && name.indexOf(prefix + " ") === 0) {
        const rest = name.slice(prefix.length + 1).trim();
        if (rest) {
            return rest;
        }
    }
    const lastSegment = String(accountPath || "").split("/").pop() || "";
    if (lastSegment.indexOf(dotPrefix) === 0 && lastSegment.length > dotPrefix.length) {
        return lastSegment.slice(dotPrefix.length);
    }
    return null;
}

function shortNames(accounts) {
    const claudeCount = accounts.filter((account) => account.harness === "claude-code").length;
    const used = {};

    return accounts.map((account) => {
        const name = String(account.name || "");
        const prefixed = {
            "claude-code": ["Claude Code", ".claude-", "C", claudeCount > 1 ? "CD" : "CL"],
            codex: ["Codex", ".codex-", "X", "CX"],
            antigravity: ["Antigravity", ".antigravity-", "A", "AG"]
        }[account.harness];
        let base = "AI";
        if (prefixed) {
            const suffix = profileSuffix(name, prefixed[0], account.account, prefixed[1]);
            base = suffix ? prefixed[2] + suffix.charAt(0).toUpperCase() : prefixed[3];
        } else if (account.harness === "kiro") {
            base = "KI";
        } else if (account.harness === "opencode") {
            base = name.toLowerCase().indexOf("openrouter") >= 0 ? "OR" : "OC";
        } else {
            const alphanumeric = name.toUpperCase().replace(/[^A-Z0-9]/g, "");
            if (alphanumeric.length >= 2) {
                base = alphanumeric.slice(0, 2);
            }
        }

        let candidate = base;
        let nextNumber = 2;
        while (used[candidate]) {
            candidate = base + nextNumber;
            nextNumber += 1;
        }
        used[candidate] = true;
        return candidate;
    });
}

function groupDigits(digits) {
    return digits.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

function formatMoney(amount, currency) {
    if (currency === "USD") {
        if (amount > 0 && amount < 0.01) {
            return "<$0.01";
        }
        const parts = amount.toFixed(2).split(".");
        return "$" + groupDigits(parts[0]) + "." + parts[1];
    }
    return currency ? amount.toFixed(2) + " " + currency : amount.toFixed(2) + " cr";
}

function formatCredits(raw) {
    if (!raw || (!raw.unlimited && raw.left === null)) {
        return null;
    }
    const balance = raw.left === null || raw.left === undefined ? 0 : Number(raw.left);
    if (!raw.unlimited && !Number.isFinite(balance)) {
        return null;
    }
    const usable = Boolean(raw.unlimited) || balance > 0;
    let text = "";
    if (raw.unlimited) {
        text = "∞ cr";
    } else if (raw.currency === "USD") {
        text = formatMoney(balance, "USD");
    } else if (balance > 0 && balance < 0.01) {
        text = "<0.01 cr";
    } else {
        const parts = (Math.floor(balance * 100) / 100).toFixed(2).replace(/\.?0+$/, "").split(".");
        text = groupDigits(parts[0]) + (parts[1] ? "." + parts[1] : "") + " cr";
    }
    return { text, level: usable ? "ok" : "out", usable, resets: raw.resets || null };
}

function formatPartExpiry(expiresSec, nowSec) {
    if (!Number.isFinite(expiresSec)) {
        return "";
    }
    const remaining = Math.floor(expiresSec - nowSec);
    if (remaining <= 0) {
        return " · expired";
    }
    if (remaining >= 86400) {
        return " · expires in " + Math.floor(remaining / 86400) + "d";
    }
    if (remaining >= 3600) {
        return " · expires in " + Math.floor(remaining / 3600) + "h";
    }
    if (remaining >= 60) {
        return " · expires in " + Math.floor(remaining / 60) + "m";
    }
    return " · expires in " + remaining + "s";
}

function accountDetails(raw, nowSec, stale) {
    const details = [];
    const credits = raw.credits;
    if (credits) {
        const spentItems = [];
        if (Number.isFinite(credits.spent_month) && credits.spent_month >= 0) {
            spentItems.push(formatMoney(credits.spent_month, credits.currency) + " this month");
        }
        if (Number.isFinite(credits.spent) && credits.spent >= 0) {
            spentItems.push(formatMoney(credits.spent, credits.currency) + " total");
        }
        if (spentItems.length > 0) {
            details.push("Spent: " + spentItems.join(" · "));
        }
        const parts = Array.isArray(credits.parts) ? credits.parts : [];
        for (const part of parts) {
            if (!part || !Number.isFinite(part.left) || part.left <= 0) {
                continue;
            }
            const prefix = credits.currency === "USD" ? "$" : "";
            const unit = credits.currency && credits.currency !== "USD" ? " " + credits.currency : "";
            const amount = prefix + part.left.toFixed(2) + unit + " left";
            details.push(part.name + ": " + amount + formatPartExpiry(part.expires, nowSec));
        }
    }
    if (Number.isInteger(raw.banked_resets) && raw.banked_resets > 0) {
        const staleSuffix = stale ? " (last reported)" : "";
        details.push("Banked resets: " + raw.banked_resets + " available" + staleSuffix);
    }
    return details;
}

function shortPoolName(rawName) {
    const trimmed = String(rawName || "").trim();
    if (/^gemini/i.test(trimmed)) {
        return "Gemini";
    }
    if (/claude.*gpt/i.test(trimmed)) {
        return "Claude & GPT";
    }
    return trimmed.replace(/\s+models?$/i, "");
}

function durationLabel(minutes) {
    if (!minutes || minutes <= 0) {
        return "limit";
    }
    if (minutes === 10080) {
        return "wk";
    }
    if (minutes % 1440 === 0) {
        return (minutes / 1440) + "d";
    }
    return minutes % 60 === 0 ? (minutes / 60) + "h" : minutes + "m";
}

function windowTitle(name, minutes) {
    if (minutes === 300 || name === "5h") {
        return "5-hour";
    }
    if (minutes === 10080 || name === "weekly") {
        return "weekly";
    }
    if (minutes === 1440) {
        return "daily";
    }
    if (minutes > 0 && minutes < 1440 && minutes % 60 === 0) {
        return (minutes / 60) + "-hour";
    }
    return name || "window";
}

function paceNote(pct, pace, minutes, resets, read, nowSec, awaiting) {
    if (pct <= 0.5 || awaiting || pace === null || pace === undefined) {
        return "";
    }
    if (pace <= -10) {
        return "Runs out early at this pace";
    }
    if (pace < 15 || !minutes || minutes < 1440 || !resets || !read) {
        return "";
    }
    const duration = minutes * 60;
    if (Math.min(duration, Math.max(0, resets - nowSec)) * 5 >= duration) {
        return "";
    }
    const elapsed = duration - Math.min(duration, Math.max(0, resets - read));
    if (elapsed <= 0) {
        return "";
    }
    const usedPct = Math.min(100, Math.max(0, 100 - pct));
    return Math.round(Math.min(100, Math.max(0, 100 - usedPct * (duration / elapsed)))) + "% will expire unused";
}

function parseReport(input, nowSec) {
    const raw = typeof input === "string" ? JSON.parse(input) : input;
    if (!raw || typeof raw !== "object" || !Array.isArray(raw.accounts)) {
        throw new Error("Unsupported quota response");
    }
    const now = Number.isFinite(nowSec) ? nowSec : Math.floor(Date.now() / 1000);
    const assignedNames = shortNames(raw.accounts);
    const accounts = raw.accounts.map((account, index) => normalizeAccount(account, assignedNames[index], now));
    return { now: now, accounts: accounts, lanes: orderPools(accounts, now) };
}

function preparePoolWindows(pools, rawRead, oldFailed, nowSec) {
    const poolWins = [];
    for (const pool of pools) {
        const rawWindows = Array.isArray(pool.windows) ? pool.windows : [];
        const sorted = rawWindows.slice().sort((first, second) => (first.minutes || 1e9) - (second.minutes || 1e9));
        const verified = !oldFailed && !sorted.some((win) => Boolean(win.resets && win.resets <= nowSec));
        const prepared = sorted.map((win) => {
            const pct = Math.min(100, Math.max(0, Number(win.left) || 0));
            const awaiting = Boolean(win.resets && win.resets <= nowSec);
            const exhausted = pct <= 0.5 && !awaiting;
            const leftSec = win.resets ? win.resets - nowSec : 0;
            const expiring = Boolean(
                verified && !exhausted && !awaiting && win.minutes >= 1440
                && pct >= 5 && leftSec > 0 && leftSec <= win.minutes * 12
            );
            let pace = null;
            if (win.pace !== null && win.pace !== undefined) {
                pace = win.pace;
            } else if (win.minutes >= 1440 && win.resets && rawRead) {
                const duration = win.minutes * 60;
                pace = pct - (Math.min(duration, Math.max(0, win.resets - rawRead)) / duration * 100);
            }
            return {
                poolName: pool.name,
                name: win.name,
                minutes: win.minutes || null,
                pct: pct,
                resets: awaiting ? null : (win.resets || null),
                awaitingRefresh: awaiting,
                exhausted: exhausted,
                expiring: expiring,
                pace: pace,
                paceNote: paceNote(pct, pace, win.minutes, win.resets, rawRead, nowSec, awaiting)
            };
        });
        if (prepared.length > 0) {
            poolWins.push(prepared);
        }
    }
    return poolWins;
}

function buildAccountWindows(poolWins, hasParent) {
    const parentWins = hasParent ? (poolWins[0] || []) : [];
    const windows = [];
    for (const poolGroup of poolWins) {
        const poolName = poolGroup[0].poolName;
        const prefix = poolName ? shortPoolName(poolName) + " " : "";
        for (const win of poolGroup) {
            const ownBlocker = poolGroup.find((other) => (other.minutes || 0) > (win.minutes || 0) && other.exhausted);
            const parentBlocker = (poolName !== null && hasParent)
                ? parentWins.find((other) => (other.minutes || 0) >= (win.minutes || 0) && other.exhausted)
                : null;
            const blockedBy = (ownBlocker || parentBlocker) ? durationLabel((ownBlocker || parentBlocker).minutes) : null;
            windows.push({
                label: prefix + windowTitle(win.name, win.minutes),
                minutes: win.minutes,
                remainingPct: win.pct,
                level: (win.exhausted || blockedBy) ? "out" : levelFor(win.pct, win.awaitingRefresh),
                resets: win.resets,
                exhausted: win.exhausted,
                awaitingRefresh: win.awaitingRefresh,
                blockedBy: blockedBy,
                expiring: win.expiring,
                pace: win.pace,
                paceNote: win.paceNote
            });
        }
    }
    return windows;
}

function normalizeAccount(raw, shortName, nowSec) {
    const stale = Boolean(raw.problem);
    const oldFailed = Boolean(stale && raw.read && (nowSec - raw.read > 3600));
    const credits = formatCredits(raw.credits);
    const isBalance = raw.harness === "kiro" || raw.harness === "opencode";
    const pools = (Array.isArray(raw.pools) ? raw.pools : [])
        .slice()
        .sort((first, second) => Number(first.name !== null) - Number(second.name !== null));
    const hasParent = pools.some((pool) => pool.name === null && Array.isArray(pool.windows) && pool.windows.length > 0);
    const poolWins = preparePoolWindows(pools, raw.read, oldFailed, nowSec);
    const windows = buildAccountWindows(poolWins, hasParent);
    const independentPools = hasParent ? [poolWins[0]] : poolWins;
    const codexLong = (raw.harness === "codex" && hasParent)
        ? independentPools[0].filter((win) => (win.minutes || 0) >= 1440).sort((a, b) => a.pct - b.pct)[0] || null
        : null;

    let reading = "—";
    let level = "error";
    if ((isBalance || (codexLong && codexLong.exhausted)) && credits) {
        reading = credits.text;
        level = credits.level;
    } else if (independentPools.length > 0) {
        const minimums = independentPools.map((group) => Math.min(...group.map((win) => win.pct)));
        const allExhausted = independentPools.every((group) => group.some((win) => win.exhausted));
        const allAwaiting = independentPools.every((group) => group.every((win) => win.awaitingRefresh));
        reading = allExhausted ? "☠" : minimums.map((val) => String(Math.floor(val))).join("/") + "%";
        level = levelFor(Math.max(...minimums), allAwaiting);
    }
    if (stale && reading !== "—") {
        reading += " !";
    }

    return {
        id: raw.harness + ":" + raw.account,
        harness: raw.harness,
        label: raw.name,
        short: shortName,
        plan: raw.plan || null,
        read: raw.read || null,
        problem: raw.problem || null,
        stale: stale,
        oldFailed: oldFailed,
        isBalance: isBalance,
        hasParent: hasParent,
        poolWins: poolWins,
        windows: windows,
        credits: credits,
        details: accountDetails(raw, nowSec, stale),
        reading: reading,
        level: level
    };
}

function scorePoolLane(status, blockedUntil, availableNow, unverified, expiringWin, surplus, nowSec) {
    if (status === "blocked") {
        return -1000 - (blockedUntil > nowSec ? (blockedUntil - nowSec) / 3600 : 999);
    }
    if (status === "credits") {
        return -250;
    }
    if (availableNow < 10) {
        return -500 + Math.min(surplus, availableNow);
    }
    if (unverified) {
        return -150 + Math.min(100, Math.max(-90, Math.min(surplus, availableNow))) * 0.4;
    }
    if (expiringWin) {
        return 1000 + expiringWin.pct / Math.max(0.25, (expiringWin.resets - nowSec) / 3600);
    }
    return Math.min(surplus, availableNow);
}

function orderPools(accounts, nowSec) {
    const ranked = [];
    for (const account of accounts) {
        if (account.isBalance) {
            continue;
        }
        if (account.poolWins.length === 0) {
            ranked.push({ label: account.label, status: "error", surplusPts: null, score: -2000 });
            continue;
        }
        const parentGroup = account.hasParent ? account.poolWins[0] : [];
        const built = [];
        for (const group of account.poolWins) {
            const poolName = group[0].poolName;
            const isSubPool = account.hasParent && poolName !== null;
            const effective = isSubPool ? parentGroup.concat(group) : group;
            const availableNow = Math.min(...effective.map((win) => win.pct));
            const exhausted = effective.filter((win) => win.exhausted);
            const blockedUntil = exhausted.length > 0 ? Math.max(...exhausted.map((win) => win.resets || 0)) : 0;
            const longWins = effective.filter((win) => (win.minutes || 0) >= 1440);
            const paces = longWins.map((win) => win.pace).filter((val) => val !== null && val !== undefined);
            const pace = paces.length > 0 ? Math.min(...paces) : null;
            const surplus = pace === null ? 0 : pace;
            const unverified = account.oldFailed || effective.some((win) => win.awaitingRefresh);
            const useCredits = exhausted.length > 0 && account.harness === "codex"
                && poolName === null && Boolean(account.credits && account.credits.usable);
            let status = "available";
            if (useCredits) {
                status = "credits";
            } else if (exhausted.length > 0) {
                status = "blocked";
            }
            const expiringWin = (status === "available" && !unverified) ? (longWins.find((win) => win.expiring) || null) : null;
            const score = scorePoolLane(status, blockedUntil, availableNow, unverified, expiringWin, surplus, nowSec);
            const label = poolName ? account.label + " · " + shortPoolName(poolName) : account.label;
            const lane = { label: label, status: status, surplusPts: pace === null ? null : Math.round(pace), score: score };
            built.push({ isSubPool: isSubPool, availableNow: availableNow, lane: lane });
        }
        const parentEntry = built[0];
        for (const candidate of built) {
            const sameAsParent = candidate.isSubPool
                && candidate.lane.status === parentEntry.lane.status
                && Math.abs(candidate.lane.score - parentEntry.lane.score) < 1
                && Math.abs(candidate.availableNow - parentEntry.availableNow) < 1;
            if (!sameAsParent) {
                ranked.push(candidate.lane);
            }
        }
    }
    return ranked.sort((first, second) => second.score - first.score);
}

if (typeof module === "object" && module !== null) {
    module.exports = { formatCredits, levelFor, orderPools, parseReport, shortNames };
}
