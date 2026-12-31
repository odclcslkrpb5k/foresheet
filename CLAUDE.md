# Foresheet

A text editor for Linux (X11), in Rust, on paranoid-ui. The design, its reasons and the milestones are in
[`docs/plan.md`](docs/plan.md): update it in the same commit as what changes it.

**This repository is public.** Notes go in `claude-notes/` (gitignored), one topic per file, indexed in its `INDEX.md`: read that at the start of a session, if it is
there. Any other notes file is added to `.gitignore` before it is written. What is useful to others goes in `docs/`: no names of private projects, machines or people,
and no private paths. The commit hooks look for such names, where the maintainer's `agora` command is installed.

## Goals, in order

1. Never lose text.
2. Quick to open.
3. Quick to type in.
4. Git markers that are right, and live.
5. Large files.

## Rules

- `unsafe` is forbidden in every crate. Find the design without it.
- **No program that a repository names is ever run.** Only the crate for git starts git, by its one function (plan, section 6).
- What the toolkit lacks is asked of [paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui) and built there, never worked around here:
  [`docs/toolkit-needs.md`](docs/toolkit-needs.md).
- Nothing is copied from Mousepad or its git gutter, nor from git: they are GPL, and this is MIT. What they do may be described.
- Every fix, control and action item names its rung on the Hierarchy of Defect Controls (Eliminate, Substitute, Engineer, Administer, Protect).
- A speed claim comes with its measurement: the machine, its load, the count, median and p95. One about where time goes comes with a profile: the first
  explanation in this project's plan was wrong.

## House standard

[Paranoid TypeScript](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus its
[Rust appendix](https://github.com/odclcslkrpb5k/paranoid-typescript/blob/8eb1e4ad798cf9a79258b541120b4778747bf548/appendices/rust.md),
last read at `8eb1e4ad798cf9a79258b541120b4778747bf548`. It is maintained elsewhere: send it proposals, never edit it.

Deviations (RP-6):

- **RP-3:** the notes are a gitignored folder, `claude-notes/`, and not one file in the repository (owner, 2026-12-30).
- **RP-7:** a Cargo workspace under `crates/`, not `src/`, as in the other Rust projects.

## Commands

- `docker compose run --build --rm check`: the gate. The pre-push hook wants its pass for the exact tree, with everything staged or committed.
- `docker compose run --rm prove-checks`: the planted bugs, all of them; or `... prove-checks prove-checks PLANT...` for some. A new check, or behaviour worth
  protecting, gets one in `tools/plants.txt` and `tools/plants.sh`.
- `docker compose run --rm supply-chain`: advisories, which the gate cannot see without the network. Before a push that changes `Cargo.lock`.
- `docker compose run --rm shell CMD`: anything else, with the network.
- `... shell rust-checks test-floor --record --workspace` after adding tests, and `... shell panic-sites --record` after the gate names a new panic. Remove the panic
  if it can be removed; otherwise read the line, say why, and take its mark away.
