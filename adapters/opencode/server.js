import { BEFORE_TOOL_TIMEOUT_MS, TIMEOUT_MS, callOrk } from "./ork.js";

function formatModel(model) {
  if (!model || typeof model !== "object") return null;
  const id = typeof model.id === "string" && model.id ? model.id : null;
  if (!id) return null;
  const provider =
    typeof model.providerID === "string" && model.providerID ? model.providerID : null;
  const name = provider ? `${provider}/${id}` : id;
  const level = typeof model.variant === "string" && model.variant ? model.variant : "default";
  return { model: name, effort: { level } };
}

function additionalText(answer) {
  const text = answer?.hookSpecificOutput?.additionalContext;
  return typeof text === "string" && text.length > 0 ? text : null;
}

function sessionIdOf(data) {
  const id = data?.sessionID ?? data?.form?.sessionID ?? data?.info?.id ?? data?.id;
  return typeof id === "string" && id.length > 0 ? id : null;
}

// Why a turn has failed, in the words that its user sees.
function reasonOf(error) {
  const reason = [error?.message, error?.type].find((it) => typeof it === "string" && it);
  return reason ? { error: reason } : {};
}

// The sub-agents that go on after the turn of their session, as ork reads them.
function runningSubAgents(background) {
  if (!Array.isArray(background)) return {};
  const agents = background.filter((it) => it?.kind === "subagent" && it.childSessionID);
  return {
    background_tasks: agents.map((it) => ({
      id: it.childSessionID,
      type: "subagent",
      status: "running",
    })),
  };
}

export function createServerPlugin(defaults = {}) {
  return {
    id: "ork",
    async setup(ctx) {
      const cwd = ctx?.location?.directory ?? process.cwd();
      const metaCache = new Map();
      const models = new Map();
      const prompted = new Set();
      const checkedWindow = new Set();
      const disposers = [];
      const abort = new AbortController();

      const invoke = (event, timeoutMs = defaults.timeoutMs ?? TIMEOUT_MS) =>
        callOrk({ side: "server", cwd, ...event }, { ...defaults, timeoutMs });

      const inject = async (sessionID, text, resume) => {
        if (!text || !sessionID) return;
        try {
          const payload = resume ? { sessionID, text } : { sessionID, text, resume: false };
          await ctx?.session?.synthetic?.(payload);
        } catch {}
      };

      const resolve = async (sessionID, fallbackAgent) => {
        const cached = metaCache.get(sessionID);
        if (cached) {
          if (!cached.agentType && fallbackAgent && cached.agentID) {
            cached.agentType = fallbackAgent;
          }
          return cached;
        }
        let cur = sessionID;
        let firstAgent = typeof fallbackAgent === "string" ? fallbackAgent : null;
        const visited = new Set();
        while (cur && !visited.has(cur)) {
          visited.add(cur);
          let info = null;
          try {
            info = await ctx?.session?.get?.({ sessionID: cur });
          } catch {
            break;
          }
          if (cur === sessionID && typeof info?.agent === "string" && info.agent) {
            firstAgent = info.agent;
          }
          const parent = typeof info?.parentID === "string" && info.parentID ? info.parentID : null;
          if (!parent) break;
          cur = parent;
        }
        const entry =
          cur && cur !== sessionID
            ? { rootID: cur, agentID: sessionID, agentType: firstAgent }
            : { rootID: sessionID, agentID: null, agentType: null };
        metaCache.set(sessionID, entry);
        return entry;
      };

      const eventFor = async (hookName, sessionID, agent) => {
        const meta = await resolve(sessionID, agent);
        const known = !meta.agentID ? models.get(meta.rootID) : null;
        return {
          meta,
          payload: {
            hook_event_name: hookName,
            session_id: meta.rootID,
            ...(meta.agentID
              ? {
                  agent_id: meta.agentID,
                  ...(meta.agentType ? { agent_type: meta.agentType } : {}),
                }
              : {}),
            ...(known ? known : {}),
          },
        };
      };

      const runPrompt = async (sessionID) => {
        const { meta, payload } = await eventFor("UserPromptSubmit", sessionID);
        if (meta.agentID) {
          await invoke({ ...payload, hook_event_name: "SubagentStart" });
          return;
        }
        const waitForWindow = !checkedWindow.has(meta.rootID);
        checkedWindow.add(meta.rootID);
        const answer = await invoke({ ...payload, wait_for_window: waitForWindow });
        await inject(sessionID, additionalText(answer), false);
      };

      const addHook = async (target, name, handler) => {
        if (typeof target?.hook !== "function") return;
        try {
          const handle = await target.hook(name, handler);
          if (typeof handle?.dispose === "function") disposers.push(() => handle.dispose());
        } catch {}
      };

      await addHook(ctx?.session, "prompt", async (ev) => {
        if (!ev?.sessionID) return;
        prompted.add(ev.sessionID);
        await runPrompt(ev.sessionID);
      });

      await addHook(ctx?.session, "experimental.step", async (ev) => {
        if (!ev?.first || !ev?.sessionID) return;
        if (prompted.delete(ev.sessionID)) return;
        await runPrompt(ev.sessionID);
      });

      await addHook(ctx?.session, "context", async (ev) => {
        if (!ev?.sessionID) return;
        const parsed = formatModel(ev.model);
        if (!parsed) return;
        const meta = await resolve(ev.sessionID, ev.agent);
        if (meta.agentID) return;
        const prev = models.get(meta.rootID);
        if (prev?.model === parsed.model && prev?.effort?.level === parsed.effort.level) return;
        models.set(meta.rootID, parsed);
        await invoke({ hook_event_name: "PostToolUse", session_id: meta.rootID, ...parsed });
      });

      await addHook(ctx?.session, "experimental.idle", async (ev) => {
        if (!ev?.sessionID) return;
        prompted.delete(ev.sessionID);
        const { meta, payload } = await eventFor("Stop", ev.sessionID);
        if (meta.agentID) {
          await invoke({ ...payload, hook_event_name: "SubagentStop" });
          return;
        }
        const answer = await invoke({ ...payload, ...runningSubAgents(ev.background) });
        await inject(ev.sessionID, additionalText(answer), true);
      });

      await addHook(ctx?.tool, "execute.before", async (ev) => {
        const cmd = ev?.input?.command;
        if ((ev?.tool !== "shell" && ev?.tool !== "bash") || typeof cmd !== "string") return;
        const { payload } = await eventFor("PreToolUse", ev.sessionID, ev.agent);
        const answer = await invoke(
          { ...payload, tool_name: "Bash", tool_input: { command: cmd } },
          BEFORE_TOOL_TIMEOUT_MS,
        );
        if (answer?.hookSpecificOutput?.permissionDecision === "deny") {
          throw new Error(
            answer.hookSpecificOutput.permissionDecisionReason || "Refused by ork",
          );
        }
        await inject(ev.sessionID, additionalText(answer), false);
      });

      await addHook(ctx?.tool, "execute.after", async (ev) => {
        if (!ev?.sessionID) return;
        const name = ev.status === "error" ? "PostToolUseFailure" : "PostToolUse";
        const { payload } = await eventFor(name, ev.sessionID, ev.agent);
        await invoke(payload);
      });

      const handleBusEvent = async (ev) => {
        if (ev?.location?.directory && cwd && ev.location.directory !== cwd) return;
        const sid = sessionIdOf(ev?.data);
        if (!sid) return;
        const type = ev?.type;
        if (type === "permission.asked" || type === "form.created") {
          const { payload } = await eventFor("PermissionRequest", sid);
          await invoke(payload);
        } else if (["permission.replied", "form.replied", "form.cancelled"].includes(type)) {
          const { payload } = await eventFor("PostToolUse", sid);
          await invoke(payload);
        } else if (type === "session.execution.failed" || type === "session.execution.interrupted") {
          prompted.delete(sid);
          const name = type === "session.execution.failed" ? "StopFailure" : "Interrupt";
          const { meta, payload } = await eventFor(name, sid);
          await invoke(
            meta.agentID
              ? { ...payload, hook_event_name: "SubagentStop" }
              : { ...payload, ...reasonOf(ev.data?.error) },
          );
        } else if (type === "session.execution.started") {
          const { meta, payload } = await eventFor("SubagentStart", sid);
          if (meta.agentID) await invoke(payload);
        } else if (type === "session.execution.succeeded" || type === "session.deleted") {
          const { meta, payload } = await eventFor("SubagentStop", sid);
          if (meta.agentID) await invoke(payload);
        } else if (type === "session.compaction.ended") {
          const meta = await resolve(sid);
          if (meta.agentID) return;
          const answer = await invoke({
            hook_event_name: "SessionStart",
            source: "compact",
            session_id: meta.rootID,
          });
          await inject(meta.rootID, additionalText(answer), false);
        }
      };

      if (typeof ctx?.event?.subscribe === "function") {
        (async () => {
          try {
            const stream = ctx.event.subscribe({ signal: abort.signal });
            for await (const ev of stream) {
              try {
                await handleBusEvent(ev);
              } catch {}
            }
          } catch {}
        })();
      }

      return async () => {
        abort.abort();
        for (const dispose of disposers.splice(0)) {
          try {
            await dispose();
          } catch {}
        }
      };
    },
  };
}

export default createServerPlugin();
