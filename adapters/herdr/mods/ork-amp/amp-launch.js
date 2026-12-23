// Direct harness New Agent form (`claude`, `codex --no-daemon`, `agy`, `opencode`, `kiro-cli`) for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, v_flex } from "gpui-base";
import { div } from "gpui-kit";
import { pickFolder, spaces } from "herdr";

import { choice, renderInput, renderQuietButton, TYPE } from "./amp-widgets.js";
import { harnessLaunchSpec, LAUNCH_HARNESSES } from "./shared/identity.js";

export function renderNewAgentForm(view, t) {
  const list = spaces();
  const target = list.find((space) => space.id === view.launchId) || null;
  const spec = harnessLaunchSpec(view.launchHarness);
  const folder = view.launchDirInput.value().trim() || target?.folder || "";
  const isPickingSpace = view.menu === "destination";
  const isPickingHarness = view.menu === "launch-harness";
  const isPickingEffort = view.menu === "launch-effort";

  return v_flex().w_full().flex_none().gap(5)
    .child(div().text_size(TYPE.title).font_semibold().child("New agent")).child(
      choice(t, "launch-harness", "Harness · " + spec.label + " ▾", (cx) => {
        view.menu = isPickingHarness ? "" : "launch-harness";
        cx.notify();
      }),
    ).when(isPickingHarness, (el) =>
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
    ).when(spec.takesModel, (el) =>
      el.child(div().text_size(TYPE.body).font_semibold().child("Model")).child(
          h_flex().w_full().child(
              renderInput(view, view.launchModelInput, t).accessibility_label(
                "Model identifier (optional)",
              ),
            ),
        ),
    ).when(spec.takesEffort, (el) =>
      el.child(
          choice(
            t,
            "launch-effort",
            "Effort · " + (view.launchEffort || "Default") + " ▾",
            (cx) => {
              view.menu = isPickingEffort ? "" : "launch-effort";
              cx.notify();
            },
          ),
        ).when(isPickingEffort, (inner) =>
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
    ).when(list.length > 0, (el) =>
      el.child(
          choice(
            t,
            "destination",
            "Space · " + (target ? target.name : "Choose space") + " ▾",
            (cx) => {
              view.menu = isPickingSpace ? "" : "destination";
              cx.notify();
            },
          ),
        ).when(isPickingSpace, (inner) =>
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
    ).child(div().text_size(TYPE.body).font_semibold().child("Directory")).child(
      h_flex().w_full().gap(5).child(
          renderInput(view, view.launchDirInput, t).accessibility_label(
            "Working directory for the new agent",
          ),
        ).when(!target || target.machine == null, (el) =>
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
    ).when(spec.takesPrompt, (el) =>
      el.child(div().text_size(TYPE.body).font_semibold().child("First prompt")).child(
          h_flex().w_full().child(
              renderInput(view, view.missionInput, t).accessibility_label(
                "First prompt for the new agent (optional)",
              ),
            ),
        ),
    ).child(
      h_flex().w_full().items_center().gap(6).child(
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
        ).child(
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
