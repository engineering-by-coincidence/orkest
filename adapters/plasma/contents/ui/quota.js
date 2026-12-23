// Pure quota model for the Plasma 6 widget (Qt 6 QJSEngine and Node.js compatible).
// Rules: shortNames (CL/CD/C<X>, CX, AG, KI, OR); levels (<=0.5 out or awaiting when resets <= now, <20 low,
// <50 mid, >=50 ok); unnamed parent pool + named sub-pools; windows sorted shortest first; 5-tier pool order.

function shellQuote(s) { return "'" + String(s).replace(/'/g, "'\\''") + "'"; }
function buildCommand(orkPath, mode) {
    const base = shellQuote(orkPath || "ork") + " quota --json";
    return mode === "cached" ? base + " --cached" : (mode === "refresh" ? base + " --refresh" : base);
}
function nextQueuedMode(queued, incoming) {
    const rank = function(m) { return m === "refresh" ? 2 : (m === "due" ? 1 : 0); };
    return (!queued || rank(incoming) > rank(queued)) ? incoming : queued;
}
function shouldRefreshOnOpen(lastDueSec, accounts, nowSec, intervalSec) {
    if (!lastDueSec || nowSec - lastDueSec >= intervalSec) return true;
    if (nowSec - lastDueSec < 60) return false;
    const reads = (accounts || []).map(function(a) { return a.read; }).filter(Boolean);
    return reads.length === 0 || (nowSec - Math.min.apply(null, reads)) >= intervalSec;
}
function levelFor(pct, awaiting) { return pct <= 0.5 ? (awaiting ? "awaiting" : "out") : (pct < 20 ? "low" : (pct < 50 ? "mid" : "ok")); }
function profileSuffix(name, prefix, path, dot) {
    if (name && name.indexOf(prefix + " ") === 0) { const rest = name.slice(prefix.length + 1).trim(); if (rest) return rest; }
    const last = String(path || "").split("/").pop() || "";
    return last.indexOf(dot) === 0 && last.length > dot.length ? last.slice(dot.length) : null;
}

function shortNames(accounts) {
    const claudeCount = accounts.filter(function(a) { return a.harness === "claude-code"; }).length, used = {};
    return accounts.map(function(acc) {
        const name = String(acc.name || "");
        let base = "AI";
        if (acc.harness === "claude-code") { const s = profileSuffix(name, "Claude Code", acc.account, ".claude-"); base = s ? "C" + s.charAt(0).toUpperCase() : (claudeCount > 1 ? "CD" : "CL"); }
        else if (acc.harness === "codex") { const s = profileSuffix(name, "Codex", acc.account, ".codex-"); base = s ? "X" + s.charAt(0).toUpperCase() : "CX"; }
        else if (acc.harness === "antigravity") { const s = profileSuffix(name, "Antigravity", acc.account, ".antigravity-"); base = s ? "A" + s.charAt(0).toUpperCase() : "AG"; }
        else if (acc.harness === "kiro") base = "KI";
        else if (acc.harness === "opencode") base = name.toLowerCase().indexOf("openrouter") >= 0 ? "OR" : "OC";
        else { const clean = name.toUpperCase().replace(/[^A-Z0-9]/g, ""); if (clean.length >= 2) base = clean.slice(0, 2); }
        let c = base, n = 2; while (used[c]) { c = base + n; n += 1; } used[c] = true; return c;
    });
}

function groupDigits(s) { return s.replace(/\B(?=(\d{3})+(?!\d))/g, ","); }
function formatMoney(v, cur) {
    if (cur === "USD") { if (v > 0 && v < 0.01) return "<$0.01"; const p = v.toFixed(2).split("."); return "$" + groupDigits(p[0]) + "." + p[1]; }
    return cur ? v.toFixed(2) + " " + cur : v.toFixed(2) + " cr";
}
function formatCredits(raw) {
    if (!raw || (!raw.unlimited && raw.left === null)) return null;
    const bal = raw.left === null || raw.left === undefined ? 0 : Number(raw.left);
    if (!raw.unlimited && !Number.isFinite(bal)) return null;
    const usable = Boolean(raw.unlimited) || bal > 0;
    let text = raw.unlimited ? "∞ cr" : (raw.currency === "USD" ? formatMoney(bal, "USD") : (bal > 0 && bal < 0.01 ? "<0.01 cr" : ""));
    if (!text) { const p = (Math.floor(bal * 100) / 100).toFixed(2).replace(/\.?0+$/, "").split("."); text = groupDigits(p[0]) + (p[1] ? "." + p[1] : "") + " cr"; }
    return { text: text, level: usable ? "ok" : "out", usable: usable, resets: raw.resets || null };
}
function accountDetails(raw, now, stale) {
    const out = [], cr = raw.credits;
    if (cr) {
        const sm = Number.isFinite(cr.spent_month) && cr.spent_month >= 0 ? formatMoney(cr.spent_month, cr.currency) + " this month" : "";
        const st = Number.isFinite(cr.spent) && cr.spent >= 0 ? formatMoney(cr.spent, cr.currency) + " total" : "";
        const spent = [sm, st].filter(Boolean).join(" · ");
        if (spent) out.push("Spent: " + spent);
        const parts = Array.isArray(cr.parts) ? cr.parts : [];
        for (let i = 0; i < parts.length; i++) {
            const p = parts[i]; if (!p || !Number.isFinite(p.left) || p.left <= 0) continue;
            const amt = cr.currency === "USD" ? "$" + p.left.toFixed(2) + " left" : (cr.currency ? p.left.toFixed(2) + " " + cr.currency + " left" : p.left.toFixed(2) + " left");
            const s = Number.isFinite(p.expires) ? Math.floor(p.expires - now) : null;
            const exp = s === null ? "" : (s <= 0 ? " · expired" : " · expires in " + (s >= 86400 ? Math.floor(s / 86400) + "d" : (s >= 3600 ? Math.floor(s / 3600) + "h" : (s >= 60 ? Math.floor(s / 60) + "m" : s + "s"))));
            out.push(p.name + ": " + amt + exp);
        }
    }
    if (Number.isInteger(raw.banked_resets) && raw.banked_resets > 0) out.push("Banked resets: " + raw.banked_resets + " available" + (stale ? " (last reported)" : ""));
    return out;
}
function shortPoolName(raw) { const t = String(raw || "").trim(); return /^gemini/i.test(t) ? "Gemini" : (/claude.*gpt/i.test(t) ? "Claude & GPT" : t.replace(/\s+models?$/i, "")); }
function durationLabel(m) { return (!m || m <= 0) ? "limit" : (m === 10080 ? "wk" : (m % 1440 === 0 ? (m / 1440) + "d" : (m % 60 === 0 ? (m / 60) + "h" : m + "m"))); }
function windowTitle(name, m) { return (m === 300 || name === "5h") ? "5-hour" : ((m === 10080 || name === "weekly") ? "weekly" : (m === 1440 ? "daily" : ((m > 0 && m < 1440 && m % 60 === 0) ? (m / 60) + "-hour" : (name || "window")))); }

function paceNote(pct, pace, mins, resets, read, now, awaiting) {
    if (pct <= 0.5 || awaiting || pace === null || pace === undefined) return "";
    if (pace <= -10) return "Runs out early at this pace";
    if (pace < 15 || !mins || mins < 1440 || !resets || !read) return "";
    const dur = mins * 60;
    if (Math.min(dur, Math.max(0, resets - now)) * 5 >= dur) return "";
    const elapsed = dur - Math.min(dur, Math.max(0, resets - read));
    if (elapsed <= 0) return "";
    return Math.round(Math.min(100, Math.max(0, 100 - Math.min(100, Math.max(0, 100 - pct)) * (dur / elapsed)))) + "% will expire unused";
}

function parseReport(input, nowSec) {
    const raw = typeof input === "string" ? JSON.parse(input) : input;
    if (!raw || typeof raw !== "object" || !Array.isArray(raw.accounts)) throw new Error("Unsupported quota response");
    const now = Number.isFinite(nowSec) ? nowSec : Math.floor(Date.now() / 1000);
    const shorts = shortNames(raw.accounts);
    const accounts = raw.accounts.map(function(acc, i) { return normalizeAccount(acc, shorts[i], now); });
    return { now: now, accounts: accounts, lanes: orderPools(accounts, now) };
}

function normalizeAccount(raw, shortName, now) {
    const stale = Boolean(raw.problem), oldFailed = Boolean(stale && raw.read && (now - raw.read > 3600));
    const credits = formatCredits(raw.credits), isBalance = raw.harness === "kiro" || raw.harness === "opencode";
    const pools = (Array.isArray(raw.pools) ? raw.pools : []).slice().sort(function(a, b) {
        return (a.name === null) === (b.name === null) ? 0 : (a.name === null ? -1 : 1);
    });
    const hasParent = pools.some(function(p) { return p.name === null && Array.isArray(p.windows) && p.windows.length > 0; });
    const poolWins = [];
    for (let i = 0; i < pools.length; i++) {
        const p = pools[i];
        const sorted = (Array.isArray(p.windows) ? p.windows : []).slice().sort(function(a, b) { return (a.minutes || 1e9) - (b.minutes || 1e9); });
        const verified = !oldFailed && !sorted.some(function(w) { return w.resets && w.resets <= now; });
        const prep = sorted.map(function(w) {
            const pct = Math.min(100, Math.max(0, Number(w.left) || 0)), awaiting = Boolean(w.resets && w.resets <= now);
            const exh = pct <= 0.5 && !awaiting, leftSec = w.resets ? w.resets - now : 0;
            const exp = Boolean(verified && !exh && !awaiting && w.minutes >= 1440 && pct >= 5 && leftSec > 0 && leftSec <= w.minutes * 12);
            const pace = (w.pace !== null && w.pace !== undefined) ? w.pace : (w.minutes >= 1440 && w.resets && raw.read
                ? pct - (Math.min(w.minutes * 60, Math.max(0, w.resets - raw.read)) / (w.minutes * 60) * 100) : null);
            return { poolName: p.name, name: w.name, minutes: w.minutes || null, pct: pct, resets: awaiting ? null : (w.resets || null), awaitingRefresh: awaiting, exhausted: exh, expiring: exp, pace: pace, paceNote: paceNote(pct, pace, w.minutes, w.resets, raw.read, now, awaiting) };
        });
        if (prep.length > 0) poolWins.push(prep);
    }
    const parentWins = hasParent ? (poolWins[0] || []) : [], windows = [];
    for (let i = 0; i < poolWins.length; i++) {
        const pw = poolWins[i], pName = pw[0].poolName, prefix = pName ? shortPoolName(pName) + " " : "";
        for (let j = 0; j < pw.length; j++) {
            const w = pw[j];
            const blocker = pw.find(function(o) { return (o.minutes || 0) > (w.minutes || 0) && o.exhausted; })
                || (pName !== null && hasParent ? parentWins.find(function(o) { return (o.minutes || 0) >= (w.minutes || 0) && o.exhausted; }) : null);
            const blockedBy = blocker ? durationLabel(blocker.minutes) : null;
            windows.push({ label: prefix + windowTitle(w.name, w.minutes), minutes: w.minutes, remainingPct: w.pct, level: (w.exhausted || blockedBy) ? "out" : levelFor(w.pct, w.awaitingRefresh), resets: w.resets, exhausted: w.exhausted, awaitingRefresh: w.awaitingRefresh, blockedBy: blockedBy, expiring: w.expiring, pace: w.pace, paceNote: w.paceNote });
        }
    }
    const indep = hasParent ? [poolWins[0]] : poolWins;
    const codexLong = raw.harness === "codex" && hasParent ? indep[0].filter(function(w) { return (w.minutes || 0) >= 1440; }).sort(function(a, b) { return a.pct - b.pct; })[0] : null;
    let reading = "—", level = "error";
    if ((isBalance || (codexLong && codexLong.exhausted)) && credits) { reading = credits.text; level = credits.level; }
    else if (indep.length > 0) {
        const vals = indep.map(function(pw) { return Math.min.apply(null, pw.map(function(w) { return w.pct; })); });
        const allExh = indep.every(function(pw) { return pw.some(function(w) { return w.exhausted; }); });
        const allAwait = indep.every(function(pw) { return pw.every(function(w) { return w.awaitingRefresh; }); });
        reading = allExh ? "☠" : vals.map(function(v) { return String(Math.floor(v)); }).join("/") + "%";
        level = levelFor(Math.max.apply(null, vals), allAwait);
    }
    if (stale && reading !== "—") reading += " !";
    return { id: raw.harness + ":" + raw.account, harness: raw.harness, label: raw.name, short: shortName, plan: raw.plan || null, read: raw.read || null, problem: raw.problem || null, stale: stale, oldFailed: oldFailed, isBalance: isBalance, hasParent: hasParent, poolWins: poolWins, windows: windows, credits: credits, details: accountDetails(raw, now, stale), reading: reading, level: level };
}

function orderPools(accounts, now) {
    const out = [];
    for (let a = 0; a < accounts.length; a++) {
        const acc = accounts[a];
        if (acc.isBalance) continue;
        if (acc.poolWins.length === 0) { out.push({ label: acc.label, status: "error", surplusPts: null, score: -2000 }); continue; }
        const parent = acc.hasParent ? acc.poolWins[0] : [], built = [];
        for (let i = 0; i < acc.poolWins.length; i++) {
            const ws = acc.poolWins[i], pName = ws[0].poolName, isSub = acc.hasParent && pName !== null, eff = isSub ? parent.concat(ws) : ws;
            const avail = Math.min.apply(null, eff.map(function(w) { return w.pct; })), exh = eff.filter(function(w) { return w.exhausted; });
            const blockedUntil = exh.length ? Math.max.apply(null, exh.map(function(w) { return w.resets || 0; })) : 0;
            const long = eff.filter(function(w) { return (w.minutes || 0) >= 1440; });
            const paces = long.map(function(w) { return w.pace; }).filter(function(p) { return p !== null && p !== undefined; });
            const pace = paces.length ? Math.min.apply(null, paces) : null, surplus = pace === null ? 0 : pace;
            const unverified = acc.oldFailed || eff.some(function(w) { return w.awaitingRefresh; });
            const useCr = exh.length > 0 && acc.harness === "codex" && pName === null && acc.credits && acc.credits.usable;
            const status = useCr ? "credits" : (exh.length > 0 ? "blocked" : "available");
            const exp = status === "available" && !unverified ? long.filter(function(w) { return w.expiring; })[0] : null;
            const score = status === "blocked" ? (-1000 - (blockedUntil > now ? (blockedUntil - now) / 3600 : 999))
                : (status === "credits" ? -250 : (avail < 10 ? (-500 + Math.min(surplus, avail))
                : (unverified ? (-150 + Math.min(100, Math.max(-90, Math.min(surplus, avail))) * 0.4)
                : (exp ? (1000 + exp.pct / Math.max(0.25, (exp.resets - now) / 3600)) : Math.min(surplus, avail)))));
            built.push({ isSub: isSub, avail: avail, lane: { label: pName ? acc.label + " · " + shortPoolName(pName) : acc.label, status: status, surplusPts: pace === null ? null : Math.round(pace), score: score } });
        }
        const par = built[0];
        for (let i = 0; i < built.length; i++) {
            const b = built[i];
            if (b.isSub && b.lane.status === par.lane.status && Math.abs(b.lane.score - par.lane.score) < 1 && Math.abs(b.avail - par.avail) < 1) continue;
            out.push(b.lane);
        }
    }
    return out.sort(function(x, y) { return y.score - x.score; });
}

function panelSummary(accounts, vertical) {
    return (!accounts || !accounts.length) ? "Ork Quota" : accounts.map(function(a) { return a.short + " " + a.reading; }).join(vertical ? "\n" : " · ");
}

function hoverDetails(accounts) {
    if (!accounts || !accounts.length) return "No quota readings yet";
    return accounts.map(function(a) {
        const wins = a.windows.map(function(w) { return w.label + " " + (w.exhausted || w.blockedBy ? "used up" : Math.floor(w.remainingPct) + "%"); }).join(", ");
        const cr = a.credits ? a.credits.text : "";
        return a.label + ": " + ([wins, cr].filter(Boolean).join(" · ") || (a.problem || "Unavailable")) + (a.stale && (wins || cr) ? " (stale)" : "");
    }).join("\n");
}

if (typeof module === "object" && module !== null) {
    module.exports = { buildCommand: buildCommand, formatCredits: formatCredits, hoverDetails: hoverDetails, levelFor: levelFor, nextQueuedMode: nextQueuedMode, orderPools: orderPools, panelSummary: panelSummary, parseReport: parseReport, shortNames: shortNames, shouldRefreshOnOpen: shouldRefreshOnOpen };
}
