# Foresheet

A text editor for Linux (X11), in Rust.

On a ship, the foresheet is the rope that controls the foresail; at the press, a sheet is what comes out.

In priority order, it aims for:

1. **Never losing text,** whatever crashes, fills up or writes the file meanwhile.
2. **Opening at once.**
3. **Typing without delay,** in large files and with thousands of carets.
4. **Showing what changed in git,** rightly and as it happens.
5. **Large files** that stay usable.

**Status: begun.** It opens, edits and saves files in tabs, finds and replaces, takes in what other programs write, and has what was not saved again after a crash. There is no menu yet, no "save as", no git and no
colours. [The plan](docs/plan.md) has the design, the milestones, and what is still open.

It follows the [Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and is built on
[paranoid-ui](https://github.com/odclcslkrpb5k/paranoid-ui).

## Use

```sh
foresheet [--new-window] [--wait] FILE[:LINE[:COLUMN]]...
```

Each file becomes a tab of the window that was used last. One program has all windows, whichever command they come from. `--wait` ends when the files were closed, for programs that have a text
edited, as git: `git config core.editor 'foresheet --wait'`.

| Keys | |
|---|---|
| Ctrl+S | save |
| Ctrl+W | close the tab |
| Ctrl+F, F3, Shift+F3, Escape | find and replace, the next, the one before, close the bar |
| Ctrl+Z, Ctrl+Shift+Z | undo, redo |

Files are saved by Ctrl+S only. What is not saved is copied to `~/.local/state/foresheet/recovery` two seconds after the last key, for this user's eyes only, and is removed once it is saved or
closed. A file that another program changes is read again at once if nothing here is unsaved, as one step to undo; otherwise a bar asks.

`foresheet --until-shown FILE` ends once the text is on the screen, and prints when that was, for measurements.

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check          # the gate
docker compose run --build --rm prove-checks   # plants a bug for each check
docker compose run --build --rm supply-chain   # advisories
```

`tools/desktop-bench open` and `tools/desktop-bench keys` time Foresheet, Mousepad and Sublime Text on the desktop they are run on.

## License

MIT.
