# Account quota

Captured on 2026-12-23 with Claude Code 2.1.357, Codex 0.179.0, Antigravity 1.6.3
and Kiro 3.11.0. These are read-only account requests; no prompt is sent to a model.

## Claude Code

`claude -p /usage --output-format json --no-session-persistence --strict-mcp-config
--mcp-config '{"mcpServers":{}}' --setting-sources '' --settings '{"disableAllHooks":true}'`
returns an object whose `result` is text. Session and all-model weekly lines share
an unnamed pool; model-specific weekly lines have their own pool. Percentages are
used, so the reported remainder is their complement. Values outside 0 through 100
are brought into that range; non-numeric values produce no window. A reset may
omit minutes or be absent. `TZ=UTC` makes reset dates independent of the caller's
zone. The year is the one nearest the time of the reading.

A successful exit without these lines is not a quota reading. The captured
signed-out answer contained costs and token counts instead. The plan is unknown:
the subscription introduction does not identify a tier.

Only homes found by setup with `oauthAccount` in `.claude.json` are asked. For the
default home that file is beside the directory; for another home it is inside.
`CLAUDE_CONFIG_DIR` must be unset for the default home, since setting it changes
login lookup. Authentication overrides are removed when asking a home.

## Codex

`codex app-server --stdio` accepts newline-delimited requests. After `initialize`
and the `initialized` notification, `account/rateLimits/read` returns
`rateLimitsByLimitId`, or `rateLimits` when the map is absent. Each limit has
nullable `primary` and `secondary` windows, with `usedPercent`,
`windowDurationMins` and epoch-second `resetsAt`. Percentages outside 0 through
100 are clamped rather than dropping the window. The `codex` pool is unnamed;
other pools use `limitName` or their id. `planType` names the plan.

`credits` has `hasCredits`, `unlimited` and a string `balance`, with `currency`
set to `null`. A missing balance is unknown, except that `hasCredits: false`
establishes zero. Notifications can arrive between responses and are ignored.

## Antigravity

`agy -p /usage --output-format json` returns `command.data.groups`. Each group
has a name and buckets with `window`, `remaining_fraction` and UTC `reset_time`.
Known windows are `5h` and `weekly`. Fractions outside 0 through 1 are clamped
to 0 through 100 percent left. Buckets without a numeric remaining fraction, or
explicitly marked `disabled`, are omitted. The capture included a disabled
bucket that still carried a fraction. The CLI starts the user's MCP servers.

## OpenRouter

OpenCode spends from an OpenRouter credit balance when a key is available in
`OPENROUTER_API_KEY`, or else at `openrouter.key` in
`${XDG_DATA_HOME:-~/.local/share}/opencode/auth.json`. Without a key there is no
OpenRouter account. The account uses harness `opencode`, name `OpenRouter`, and
the same OpenCode home path that `ork run` reports.

System `curl` requests `GET https://openrouter.ai/api/v1/credits` with
`--disable --silent --show-error --fail --max-time 10 --proto =https --config -`
and does not follow redirects. The URL and `Authorization: Bearer <key>` header
are sent
on `curl`'s standard input, and `OPENROUTER_API_KEY` is removed from child
environments, so the key never appears in process arguments, environments,
messages, files or logs. `data.total_credits - data.total_usage` gives the
remaining balance in `USD` (`currency: "USD"`, shown as `$37.75 left`).

## Kiro

`kiro-cli acp --agent-engine=v3 --workspace-trust=untrusted` runs in an empty
private temporary directory, also named by `KIRO_AGENT_CONFIG_DIR`. JSON-RPC 2.0
objects are exchanged one per line: `initialize`, then `_kiro/account/getUsage`
with `{}`. No session is created. Notifications are ignored.

`data.planName` names the plan. The `CREDIT` entry in `usageBreakdowns` gives
`limit - used`, or unlimited when `hasLimit` is false. Unexpired `bonusCredits`
and `addOnCredits` add `total - used`; negative balances count as zero, and
`currency` is `null`. Negative `daysUntilExpiry` means expired; zero still
counts. The date-only `billingCycleReset` is interpreted as midnight UTC.

## Used-up windows and output

A window whose usage reaches or exceeds 100 percent (or whose remaining fraction
is zero or negative) is kept with `left: 0.0` in JSON. Window `left` and `pace`
have at most one decimal in JSON. In text, windows show whole percentages
(`18% left`), while a window with nothing left shows `used up` and omits any
pace note. Credit balances keep two decimals. Unknown reset times leave an empty
cell. An account's first row shows how old its numbers are once they are at
least a minute old (`3m ago`). When a CLI cannot report quota, its row tells the
user to sign in with that CLI.

## Collection and cache

Requests run concurrently, without session variables, `OPENROUTER_API_KEY` or
inherited standard input, with `ORK_RUN` set. Deadlines are 90 seconds for
Claude Code, 30 for Codex, 60 for Antigravity, 15 for Kiro and 10 for
OpenRouter. Each request owns a process group; its remaining processes are ended
when it finishes or times out.

`quota/readings.json` is replaced atomically under the file lock `quota/lock`.
Default freshness is three minutes, or ten for Antigravity. A passed window reset
permits another try after one minute. Failures preserve the last good reading and
its time. Removed accounts are pruned. Corrupt JSON is treated as empty. An
unwritable cache does not prevent showing fresh answers, but cannot retain them.

`--refresh` asks every account; `--cached` asks none and never writes. Unknown
readings are shown with null fields and a problem. JSON reports account failures
beside the readings; these do not change the command's successful exit status.
For windows of at least a day, pace is the percentage left minus the percentage
of time left at the reading, bounded to zero through 100. In text, `-10` points
or lower shows `runs out early at this pace`; `+15` points or higher with less
than a fifth of the time left shows `N% will expire unused`.
