# Parallel work and review

Choose one observable result per change. For a queue fix, a useful acceptance test is
that a later command cannot start while an earlier waiter is between polls. A separate
change can address how long logs are retained. Neither test needs the other change.

## Brief a worker

Check `git status`, `git worktree list` and `ork status`. Agree on shared files before
editing. Give each writer a [worktree](worktrees.md) and name one person or session to integrate.
A read-only reviewer can inspect the writer's checkout.

Use this brief in a session or with `ork run --in <worktree>` and the selected harness and model.

```text
Outcome      What the user must be able to observe
Baseline     Revision and the smallest way to reproduce the problem
Ownership    Worktree, files and dependencies on other changes
Constraints  Behavior to preserve and decisions to bring back
Evidence     Failing case, focused check after the fix and any untested boundary
```

Start independent changes together. If two changes need the same interface, agree on its
behavior first. Keep a blocked change out of the queue until its prerequisite is ready.
Use `ork run follow <number> --view` for progress, see
[what it shows](worker-activity.md). Send a non-urgent finding with
`ork mail send --quiet <name> '<finding>'` so an idle recipient stays idle.

## Review the result

1. Reproduce the failure and fix through the public interface. For UI changes, compare
   the rendered control with the value the harness reported. Try a second skin or size.
2. Have a reviewer check the diff against the requested behavior and look for one way
   to break it. For read-only review by another model, use `ork consult --in <worktree>`.
   Turn a reproducible finding into a test or a focused lint rule.
3. Integrate the changes and run the shared checks once through `ork gate -- <command>`.
   Exit 75 with a deferral message means the check still needs to run. Keep the output
   path so another session can inspect it without repeating the run.
4. Record the revision, evidence, remaining risks and what was actually installed or
   published. Push what has to stay: `ork` removes [finished worktrees](worktrees.md) by itself.

Use [gate statistics](gate-stats.md) to compare turnaround, failures, interrupted waits
and overlap. A higher number of simultaneous jobs alone says little about delivery time.
