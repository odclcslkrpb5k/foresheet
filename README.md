# Foresheet

A text editor for Linux (X11), in Rust.

On a ship, the foresheet is the rope that controls the foresail; at the press, a sheet is what comes out.

In priority order, it aims for:

1. **Never losing text,** whatever crashes, fills up or writes the file meanwhile.
2. **Opening at once.**
3. **Typing without delay,** in large files and with thousands of carets.
4. **Showing what changed in git,** rightly and as it happens.
5. **Large files** that stay usable.

**Status: begun.** It is a plain editor by now: tabs that move between windows, find and replace, a menu, what other programs write, what was not saved is there again after a crash, and what has
changed since git's last commit can be gone through, read and put back. There are no colours yet. [The plan](docs/plan.md) has the design, the milestones, and what is still open.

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
| F10, or the button at the bottom left | the menu, which shows most of these |
| Ctrl+N, Ctrl+Shift+N, Ctrl+O | a new text, a new window, open |
| Ctrl+S, Ctrl+Shift+S | save, save as |
| Ctrl+W, Ctrl+Shift+W | close the tab, the window |
| Ctrl+F, F3, Shift+F3, Escape | find and replace, the next, the one before, close the bar |
| Ctrl+G | go to a line |
| Alt+Down, Alt+Up | the next change since the last commit, the one before |
| Alt+Enter | the old text of a change |
| Alt+Backspace | puts the old text back, while it is shown |
| Ctrl+Z, Ctrl+Shift+Z | undo, redo |

A tab can be dragged into another window, or out into one of its own. How texts are shown and which files were open last is in `~/.local/state/foresheet/remembered`.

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
