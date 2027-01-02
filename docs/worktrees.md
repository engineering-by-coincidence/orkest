# Worktrees

For independent work beside another writer, or beside local changes that have nothing to do with it, an
agent adds a linked Git worktree. `ork` sees to it that these stay in one place and do not pile up.

## Where they go

In `.worktrees/<task>` of the main checkout, and nowhere else. A hook refuses a `git worktree add` of an
agent with another path, and names the right one. It also lists the folder in `.git/info/exclude` unless
the repository ignores it already.

- The folder is hidden, and inside of the repository, where the sandbox of a harness lets an agent
  write and where the rules for the directory in `policy.json` apply.
- A path that only the shell knows, such as `"$DIR/fix"`, is let through. So is what the user types in a
  terminal.
- Claude Code puts the worktrees of its own sub-agents into `.claude/worktrees/`. Only a hook that adds
  them itself could change that. It would also end the clean-up that Claude Code does, and without an
  answer from it no sub-agent could start. They stay there, and go by the same rule as the others.

## When they go

`ork` removes a worktree in one of these two folders when all of this is so:

- It has no changes and no new files without a commit, Git was not told to overlook any, and no rebase,
  merge or the like has stopped halfway in it.
- All its commits are on a remote, as far as the last `git fetch` or `git push` tells. Or it has a branch,
  and one commit on the default branch of `origin` makes the same change as all of it together, apart from
  white space. That is what a squash merge leaves once the remote branch is gone.
- No open session, no worker and no other program of the user works in it.
- No other worktree or repository is in it.
- Git did nothing in it for three days: no commit, no checkout and no change of its index.
- Its ignored `.env` files are the same as in the main checkout.
- It is not locked. `git worktree lock <path>` keeps one for good.

It looks once a day in each repository, in the background, when a session gets its first prompt there.
Then it runs `git worktree remove` without `--force`. **The branch stays**, and `git worktree add
.worktrees/<task> <branch>` brings the worktree back. The commit of one without a branch stays for 30
days, as `refs/ork/removed/<commit>`. What Git ignores is gone, such as build output and reports. If the
system does not tell where programs work (`lsof` on macOS, `/proc` on Linux), everything stays.

A worktree anywhere else is for its user to remove.

## What is left

`ork worktree` lists the worktrees of a repository with their branch, how long nobody has used them and
what keeps each one. Below that is what `ork` has removed during the last 30 days. `--all` does so for
every repository where it has looked.

```text
.worktrees/search-index  feat/search-index  2m  in use
.worktrees/login-form    fix/login-form     5d  has changes without a commit
.worktrees/old-parser    feat/old-parser    9d  3 commits on no remote
removed 2d ago: .worktrees/typo (docs/typo)
```

To see a squash merge, Git has to write a commit for the comparison. In a sandbox where it may not, such a
worktree is listed with its commits on no remote.

## Files that Git ignores

A linked worktree lacks what Git ignores. When a session starts in one — at `SessionStart` in Claude Code
and OpenCode, or at the first prompt in Codex, Antigravity and Kiro — and before `ork run` starts a worker
there, `ork` copies from the main checkout every regular file that Git leaves untracked and ignores in both
and that is either:

- in the root of the main checkout with a name that begins with `.env`; or
- matched by `.worktreeinclude` in the root of the main checkout (`.gitignore` syntax, with `!` for
  exceptions).

Existing files and links are never overwritten, copies are staged in the worktree's own Git directory
with mode `0600` (new directories `0700`) and renamed into place — skipped if that is on another file
system — and the agent's environment is untouched. At most 200 files and 50 MB are copied, with `.env`
files first if there is more; without an answer from Git nothing is copied, and the agent is told why
files were left out. When files are copied, the agent is told their names once. `ork consult` copies
nothing.
