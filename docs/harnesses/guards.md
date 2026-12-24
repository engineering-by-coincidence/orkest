# Web lookup and credit spending in headless runs

Complement to [headless.md](headless.md). Seen against the real CLIs on 2026-12-23 (Claude Code
2.1.357, Codex 0.180.0, Antigravity 1.6.3, OpenCode 2.6.7 and Kiro 3.11.0), unless a line says
otherwise.

## Web lookup for a consultation

A model that reads a project could carry something out of it in a search query or a page request, so
`ork consult` switches web access off unless `--web` is given on that consultation. `--web` counts
for one question only: a follow-up `ork consult --after` without `--web` has no web access, whatever
the earlier one had, and one with `--web` has it.

| Harness     | Without `--web`                           | With `--web`                                                               |
| ----------- | ----------------------------------------- | -------------------------------------------------------------------------- |
| Claude Code | `--tools Read,Grep,Glob`                  | `--tools Read,Grep,Glob,WebSearch,WebFetch --allowedTools WebSearch,WebFetch` |
| Codex       | `-c web_search="disabled"`                | `-c web_search="live"`                                                     |
| Antigravity | `--mode plan` (cannot disable search)     | Same                                                                       |
| OpenCode    | Read/grep/glob/list permissions only      | Adds `"webfetch":"allow","websearch":"allow"` in `OPENCODE_CONFIG_CONTENT` |
| Kiro        | `--trust-tools=fs_read,grep,glob`         | `--trust-tools=fs_read,grep,glob,web_search,web_fetch`                     |

- **Claude Code:** with `Read,Grep,Glob` alone it has no web tool; adding `WebSearch,WebFetch` to both
  `--tools` and `--allowedTools` lets it search and fetch in `dontAsk` mode.
- **Codex:** web search is enabled by default, even with `sandbox_mode="read-only"` and
  `--ignore-user-config`. `-c web_search="disabled"` turns it off, and `-c web_search="live"` lets it
  look at current pages. Both work on `codex exec` and `codex exec resume`.
- **Antigravity:** `search_web` is always available and no permission rule switched it off. In
  `--mode plan` it could never open a page. Because `--web` changes nothing in its command, `ork` says
  in one line without `--web` that this model may search.
- **Kiro:** without `web_search,web_fetch` in `--trust-tools`, fetching a page was refused.
- **OpenCode:** the `webfetch` and `websearch` permission keys come from its documentation and were not
  tried against a live model.
- **`ork run` is unchanged:** in a task, the user's own harness settings decide whether the worker may
  reach the web.

## Credit spending during a Codex run

A Codex account whose included allowance runs out in the middle of a run continues on its bought credit
balance without stopping on its own.

While Codex works, it appends newline-delimited JSON events to:

```text
<codex home>/sessions/<year>/<month>/<day>/rollout-<time>-<session id>.jsonl
```

`<codex home>` is `CODEX_HOME` or `~/.codex`, and `<session id>` is the `thread_id` that the output
stream reports at its start (`thread.started`).

Lines with `"type": "event_msg"` and `"payload": {"type": "token_count", ...}` can carry a
`rate_limits` object:

```json
{
  "rate_limits": {
    "primary": { "used_percent": 45.0, "window_minutes": 10080, "resets_at": 1798322518 },
    "secondary": null,
    "credits": { "has_credits": true, "unlimited": false, "balance": "12.50" }
  }
}
```

The account is spending bought credits when:

- `primary` or `secondary` has reached `used_percent` of `100` (or more) while credits are present
  (`unlimited` is `true`, or `has_credits` with a positive balance), or
- `credits.balance` becomes smaller between two `token_count` lines written during the run.

## What follows for ork

- When quota cannot be read afresh, the last saved reading still counts: if it says a limit is used
  up and no reset has occurred between that reading and now, the run is refused as with a fresh
  reading.
- Unless a covering entry in `~/.config/ork/policy.json` has `"credits": true`, a Codex run on a
  login account needs either a reading from the last hour with something left in every matching
  limit, or a rollout log of the run that the watch can read and that carries `rate_limits` lines.
  Whenever the reading is already older than an hour at the start — or turns an hour old during the
  run — the log is required from that moment on: without one at the start the run is refused, and
  during the run it is stopped after two minutes without a readable rollout file or ten minutes
  without a first `rate_limits` line.
- While Codex works, `ork` checks the new complete lines of the session's latest rollout file every
  two seconds, and checks the log once more after the child exits so short runs report spending too.
- Each file carries its own read offset: on a resumed session (`--after`), lines already in the
  rollout file that the run goes on with are skipped, while any newer rollout file is read from its
  beginning.
- When credit spending is seen, `ork` interrupts the worker (`SIGINT`, then `SIGTERM` and `SIGKILL`
  if needed), leaves any files the worker changed in place, reports why on standard error, and
  records the reason in `record.json`.
- Partial lines in a readable rollout file stop nothing. Because Codex logs `rate_limits` after a
  request, the watch notices spending after it has begun and cannot prevent the first request.
