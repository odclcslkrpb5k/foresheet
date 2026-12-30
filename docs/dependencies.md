# Dependencies

Every dependency from outside is a review finding until it is justified here (TC-7). Each one that
`Cargo.toml` names has a row, or the gate fails (`tools/structure`). *Unsafe* counts the places in its source that begin
an `unsafe` block, function or implementation, tests included and used by us or not. (Counted 2026-12-30.)

paranoid-ui is of the same family and has no `unsafe` of its own. What it brings with it, `rustix` and `x11rb` among them, is
justified in [its own list](https://github.com/odclcslkrpb5k/paranoid-ui/blob/e43b6d9e78a1f1220981f3040e6f5d37ca3d89ac/docs/dependencies.md).

| Crate | Version | Unsafe | Used by | Why | What else there was |
|---|---|---|---|---|---|
| `rustix` | 1.1.6 | 1616 | `foresheet-instance`, `foresheet-git` | Who is on the other end of a socket, who we are, and a session of one's own; waiting for a program with a deadline and ending its group; `inotify`. All as safe functions. The version that paranoid-ui has. | `nix`: the same through the C library |
| `x11rb` | 0.14.0 | 69 | `foresheet-probe`, which nobody is given | Looks at windows and presses keys, to measure editors from outside. The version that paranoid-ui has, where its own `unsafe` is off. | |
| `proptest` | 1.12.0 | 5 | tests | Properties of every parser (TS-16). | |

## In the image that builds and checks

`Dockerfile` pins each: the base by its digest, Ubuntu's packages by the day of the snapshot, what is
downloaded by its SHA-256. `xvfb` is the X server of the tests.
