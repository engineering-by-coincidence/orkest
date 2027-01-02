# Hosted prompt hints for Codex and Claude Code

The existing Orkest prompt hook can ask [TypeSafe Jev](https://api.typesafe.ai/docs)
to classify one marked prompt. This works with GPT inside Codex and with Claude Code.
It adds no tools, starts no agent and leaves your chosen model in place.

## Enable for a session

First install a build containing the hook and check that the harness trusts it.
On Linux the hook uses /usr/bin/secret-tool and /usr/bin/curl. Review [TypeSafe pricing](https://typesafe.ai/pricing),
set a spending limit and confirm [zero data retention](https://typesafe.ai/legal/zdr)
for the account before using private data. A call can incur charges even if it times out.

Only enable this for approved work. Store the scoped key in the desktop Secret Service
once, entering it at the password prompt. Skip this if the entry already exists.

    /usr/bin/secret-tool store --label='Orkest TypeSafe Jev' service typesafe.ai account orkest

The hook needs an unlocked keyring and a single local Unix session bus via `DBUS_SESSION_BUS_ADDRESS`
or an absolute `XDG_RUNTIME_DIR` with a bus socket. It ignores `TYPESAFE_API_KEY`.
Do not export the key to your harness. Other programs with access to the same
unlocked keyring may still be able to read it.

Set `ORK_JEV=marked` for the harness session. Unset it to disable the feature.

Start a prompt with the literal lowercase prefix `jev: ` including the space. For example,

    jev: Why does the sample parser reject empty lines?

The agent still receives the original prompt. The hook sends everything after the prefix
to TypeSafe with a fixed classification question. Only mark text approved for disclosure.
There is no secret detection or redaction. The hook adds no transcript, paths, files,
session metadata or tool results to the request. Treat automated prompt sources as
capable of supplying the prefix too. Orkest workers and identified subagents are skipped.

## What the agent receives

For a choice with confidence of at least 0.90 the hook can add one locally written
suggestion for explanation, planning, diagnosis, review or implementation. This cutoff
is provisional. A suggestion never grants permission or changes the gate.
Orkest does not log the prompt or answer for this feature. The harness may record
the original prompt and the hint as usual.

The hook skips empty prompts, text above 1,500 UTF-8 bytes and escaped curl configurations
over 4,096 bytes. Key lookup and the single `jev-1.16.0` call share the hook's
remaining 500 ms budget. The hook skips either step with less than 120 ms left.
Lookup waits up to 150 ms and curl gets up to 350 ms. Missing credentials, failed calls, unexpected model identifiers,
uncertain answers and ambiguous intent all leave the usual hook response intact.
There is no fallback provider.
