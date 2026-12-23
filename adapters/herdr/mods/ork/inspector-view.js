// Agent inspector (message, steer, follow, screen preview) and direct New Agent form.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, Toggle, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { pickFolder, run, spaces } from "herdr";

import { harnessLaunchSpec, LAUNCH_HARNESSES } from "./shared/identity.js";
import { choice, iconButton, renderInput, renderQuietButton, TYPE } from "./ui.js";

function renderScreenChildren(view, t) {
  if (view.screenError) {
    return [
      div().text_size(TYPE.meta).text_color(t.blocked).child("Couldn’t read terminal output."),
    ];
  }
  if (view.screenLoading && view.screenLines.length === 0) {
    return [div().text_size(TYPE.meta).text_color(t.muted).child("Reading terminal…")];
  }
  if (view.screenLines.length === 0) {
    return [div().text_size(TYPE.meta).text_color(t.muted).child("No screen output yet")];
  }
  return view.screenLines.map((line) =>
    div()
      .text_size(TYPE.body)
      .text_color(t.foreground)
      .child(line || " "),
  );
}

export function renderAgentInspector(view, t, row) {
  const isRemote = Boolean(row.machine || row.terminal?.includes("/"));
  const isWorkerRun = row.kind === "run" || (row.runId != null && !row.session);
  const isRemoteRun = isWorkerRun && isRemote;
  const canMessage = Boolean(
    !isRemoteRun && (isWorkerRun ? row.runId != null : row.session || row.name || row.terminal),
  );
  const isPending = view.peekTerminal === row.terminal && Boolean(row.terminal);
  const mailbox = !isWorkerRun && (view.mailOnly || !row.terminal);
  let sendLabel = "Send";
  if (isWorkerRun) sendLabel = "Steer";
  else if (mailbox) sendLabel = "Mail";

  const delivery = isWorkerRun
    ? "Interrupts the worker run with new guidance and continues."
    : row.session || row.name
      ? "Submits to an idle terminal. Otherwise uses mail, which can wake the agent."
      : "Only sends when the terminal is idle.";

  return v_flex()
    .w_full()
    .p(8)
    .pl(5)
    .gap(6)
    .border_t_1()
    .border_color(t.border)
    .when(!view.composing, (container) =>
      container.child(
        h_flex()
          .w_full()
          .items_center()
          .gap(5)
          .when(canMessage, (el) =>
            el.child(
              renderQuietButton(
                "compose",
                isWorkerRun ? "Steer" : "Message",
                t,
                (_ev, cx) => {
                  view.composing = true;
                  view.moreActions = false;
                  cx.notify();
                  view.inboxInput.focus();
                },
              ).accessibility_label((isWorkerRun ? "Steer " : "Message ") + row.shortName),
            ),
          )
          .when(row.runId != null, (el) =>
            el.child(
              renderQuietButton("act-follow", "Follow", t, (_ev, cx) => {
                view.followRun(row);
                cx.notify();
              }).tooltip(
                isRemoteRun
                  ? "Open remote worker terminal"
                  : `Watch run ${row.runId} in a terminal`,
              ),
            ),
          )
          .when(Boolean(row.terminal), (el) =>
            el.child(
              choice(t, "act-peek", isPending ? "Opening…" : "Preview", (cx) =>
                view.openPeek(row, cx),
              )
                .flex_1()
                .min_w(0)
                .disabled(Boolean(view.peekTerminal))
                .tooltip("Preview live terminal (P)"),
            ),
          )
          .child(
            iconButton(
              "more-actions",
              "ork/more",
              view.moreActions ? "Close more actions" : "More actions",
              t,
              (_ev, cx) => {
                view.moreActions = !view.moreActions;
                cx.notify();
              },
            ),
          ),
      ),
    )
    .when(view.moreActions, (el) =>
      el.child(
        choice(t, "copy-name", "Copy agent name", (cx) => {
          cx.write_to_clipboard(row.fullName);
          view.setBanner("Name copied", "done");
          view.moreActions = false;
          cx.notify();
        }),
      ),
    )
    .when(view.moreActions && Boolean(row.terminal), (el) =>
      el
        .child(
          h_flex()
            .items_center()
            .gap(7)
            .child(
              renderQuietButton(
                "act-screen",
                view.showScreen ? "Hide screen" : "Screen",
                t,
                (_e, cx) => view.toggleScreen(cx),
              ).w(82),
            )
            .child(
              div()
                .flex_1()
                .min_w(0)
                .whitespace_normal()
                .text_size(TYPE.meta)
                .text_color(t.muted)
                .child("Recent output here (S)"),
            ),
        )
        .child(
          h_flex()
            .items_center()
            .gap(7)
            .child(
              renderQuietButton("act-keep-park", row.hasPane ? "Park" : "Keep", t, () =>
                run(row.hasPane ? "terminal.park" : "terminal.keep", { terminal: row.terminal }),
              ).w(82),
            )
            .child(
              div()
                .flex_1()
                .min_w(0)
                .whitespace_normal()
                .text_size(TYPE.meta)
                .text_color(t.muted)
                .child(
                  row.hasPane ? "Hide the pane and keep it running" : "Give this terminal a pane",
                ),
            ),
        ),
    )
    .when(
      view.showScreen && view.screenTerminal === row.terminal && Boolean(row.terminal),
      (el) =>
        el.child(
          v_flex()
            .w_full()
            .max_h(150)
            .p(7)
            .rounded(5)
            .bg(t.background)
            .overflow_y_scrollbar()
            .children(renderScreenChildren(view, t)),
        ),
    )
    .when(view.composing, (el) =>
      el
        .child(
          h_flex()
            .w_full()
            .items_center()
            .gap(5)
            .child(
              div()
                .flex_1()
                .min_w(0)
                .truncate()
                .text_size(TYPE.body)
                .font_semibold()
                .child("To " + row.shortName)
                .tooltip(row.fullName),
            )
            .child(
              renderQuietButton("cancel-message", "Cancel", t, (_ev, cx) => {
                view.composing = false;
                view.focusHandle.focus();
                cx.notify();
              }),
            ),
        )
        .child(
          h_flex()
            .w_full()
            .gap(5)
            .child(
              renderInput(view, view.inboxInput, t).accessibility_label(
                "Message to " + row.shortName,
              ),
            )
            .child(
              renderQuietButton(
                "act-send",
                view.isSending ? "Sending…" : sendLabel,
                t,
                (_ev, cx) => view.sendAgentMessage(cx),
                { primary: true, disabled: view.isSending || !view.inboxInput.value().trim() },
              ),
            ),
        )
        .when(!isWorkerRun && Boolean(row.terminal && (row.session || row.name)), (line) =>
          line.child(
            Toggle.new("mail-only")
              .pressed(view.mailOnly)
              .tab_stop(true)
              .cursor_pointer()
              .flex()
              .items_center()
              .gap(6)
              .h(26)
              .px(3)
              .rounded(4)
              .text_color(view.mailOnly ? t.accent : t.muted)
              .text_size(TYPE.body)
              .focus((style) => style.border_2().border_color(t.accent))
              .hover((style) => style.bg(t.hover))
              .on_change((next, cx) => {
                view.mailOnly = next;
                cx.notify();
              })
              .accessibility_label("Mailbox only")
              .child(
                div()
                  .size(15)
                  .rounded(3)
                  .border_1()
                  .border_color(t.muted)
                  .flex()
                  .items_center()
                  .justify_center()
                  .child(view.mailOnly ? "✓" : ""),
              )
              .child("Mailbox only"),
          ),
        )
        .child(
          div()
            .whitespace_normal()
            .text_size(TYPE.meta)
            .text_color(t.muted)
            .child(mailbox ? "Sends via mailbox only. May wake the agent." : delivery),
        ),
    );
}

export function renderNewAgentForm(view, t) {
  const list = spaces();
  const target = list.find((space) => space.id === view.launchId) || null;
  const spec = harnessLaunchSpec(view.launchHarness);
  const folder = view.launchDirInput.value().trim() || target?.folder || "";
  const isPickingSpace = view.menu === "destination";
  const isPickingHarness = view.menu === "launch-harness";
  const isPickingEffort = view.menu === "launch-effort";

  return v_flex()
    .w_full()
    .flex_none()
    .gap(5)
    .child(div().text_size(TYPE.title).font_semibold().child("New agent"))
    .child(
      choice(t, "launch-harness", "Harness · " + spec.label + " ▾", (cx) => {
        view.menu = isPickingHarness ? "" : "launch-harness";
        cx.notify();
      }),
    )
    .when(isPickingHarness, (el) =>
      el.children(
        LAUNCH_HARNESSES.map((item) =>
          choice(
            t,
            "harness-" + item.id,
            item.label,
            (cx) => {
              view.launchHarness = item.id;
              if (!item.efforts.includes(view.launchEffort)) view.launchEffort = "";
              view.menu = "";
              cx.notify();
            },
            item.id === spec.id,
          ),
        ),
      ),
    )
    .when(spec.takesModel, (el) =>
      el
        .child(div().text_size(TYPE.body).font_semibold().child("Model"))
        .child(
          h_flex()
            .w_full()
            .child(
              renderInput(view, view.launchModelInput, t).accessibility_label(
                "Model identifier (optional)",
              ),
            ),
        ),
    )
    .when(spec.takesEffort, (el) =>
      el
        .child(
          choice(
            t,
            "launch-effort",
            "Effort · " + (view.launchEffort || "Default") + " ▾",
            (cx) => {
              view.menu = isPickingEffort ? "" : "launch-effort";
              cx.notify();
            },
          ),
        )
        .when(isPickingEffort, (inner) =>
          inner.children(
            ["", ...spec.efforts].map((eff) =>
              choice(
                t,
                "effort-" + (eff || "default"),
                eff || "Default",
                (cx) => {
                  view.launchEffort = eff;
                  view.menu = "";
                  cx.notify();
                },
                view.launchEffort === eff,
              ),
            ),
          ),
        ),
    )
    .when(list.length > 0, (el) =>
      el
        .child(
          choice(
            t,
            "destination",
            "Space · " + (target ? target.name : "Choose space") + " ▾",
            (cx) => {
              view.menu = isPickingSpace ? "" : "destination";
              cx.notify();
            },
          ),
        )
        .when(isPickingSpace, (inner) =>
          inner.children(
            list.map((space) =>
              choice(
                t,
                "target-" + space.id,
                space.folder ? `${space.name} · ${space.folder}` : space.name,
                (cx) => {
                  view.launchId = space.id;
                  if (space.folder) view.launchDirInput.set_value(space.folder);
                  view.menu = "";
                  cx.notify();
                },
                space.id === target?.id,
              ).tooltip(space.folder || space.name),
            ),
          ),
        ),
    )
    .child(div().text_size(TYPE.body).font_semibold().child("Directory"))
    .child(
      h_flex()
        .w_full()
        .gap(5)
        .child(
          renderInput(view, view.launchDirInput, t).accessibility_label(
            "Working directory for the new agent",
          ),
        )
        .when(!target || target.machine == null, (el) =>
          el.child(
            renderQuietButton("browse-dir", "Browse…", t, (_ev, cx) => {
              cx.spawn(async (asyncCx) => {
                const picked = await pickFolder({ prompt: "Choose" });
                if (picked && !view.isDisposed) {
                  view.launchDirInput.set_value(picked);
                  asyncCx.notify();
                }
              });
            }),
          ),
        ),
    )
    .when(spec.takesPrompt, (el) =>
      el
        .child(div().text_size(TYPE.body).font_semibold().child("First prompt"))
        .child(
          h_flex()
            .w_full()
            .child(
              renderInput(view, view.missionInput, t).accessibility_label(
                "First prompt for the new agent (optional)",
              ),
            ),
        ),
    )
    .child(
      h_flex()
        .w_full()
        .items_center()
        .gap(6)
        .child(
          renderQuietButton(
            "cancel-start",
            "Cancel",
            t,
            (_ev, cx) => {
              view.showMission = false;
              view.menu = "";
              view.focusHandle.focus();
              cx.notify();
            },
            { disabled: view.isSending },
          ),
        )
        .child(
          renderQuietButton(
            "launch-agent",
            view.isSending ? "Starting…" : "Start agent",
            t,
            (_ev, cx) => view.spawnNewAgent(cx),
            {
              primary: true,
              disabled: view.isSending || (!folder && !target),
            },
          ),
        ),
    );
}
