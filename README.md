# Foresheet

A text editor for Linux (X11), in Rust.

On a ship, the foresheet is the rope that controls the foresail; at the press, a sheet is what comes out.

In priority order, it aims for:

1. **Never losing text,** whatever crashes, fills up or writes the file meanwhile.
2. **Opening at once.**
3. **Typing without delay,** in large files and with thousands of carets.
4. **Showing what changed in git,** rightly and as it happens.
5. **Large files** that stay usable.

**Status: usable, and young.** Tabs that move between windows, find and replace, what other programs write, and what was not saved is there again after a crash. Marks beside the text show what has changed
since git's last commit, and code has colours in 170 languages. Many carets work as in Sublime Text. Files can have up to 2 GB, if there is memory to save them.
[The plan](docs/plan.md) has the design, the milestones, and what is open.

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
| Alt+Enter, or a click on a mark | the old text of a change, at its lines, with the words that are others now |
| Ctrl++, Ctrl+-, Ctrl+0 | larger text, smaller, as large as the desktop's |
| Alt+Backspace, or "Revert" | puts the old text back, while it is shown |
| Tab, Shift+Tab | the next stop, or selected lines in and out: with tabs or spaces, as the file has it |
| Ctrl+Z, Ctrl+Shift+Z | undo, redo |

### Several carets

| Keys | |
|---|---|
| Ctrl+D | the word, and then the next that is the same as well |
| Ctrl+K, Ctrl+D | leaves out the last one, and goes on to the next |
| Ctrl+Shift+D, Alt+F3 | all that are the same |
| Alt+Enter while finding | all that is found |
| Ctrl+Shift+L | one for each selected line |
| Alt+Shift+Up, Alt+Shift+Down | another above, below |
| Ctrl and a click or a drag | another where the mouse is |
| the middle button dragged, or the right one with Shift | a column |
| Ctrl+U, Escape | takes back the last change of the carets, leaves one |

Each copies and pastes its own, and all that they do at once is one step to undo.

The background is in the menu, with some to choose and any other by its number; all colours are made to be read on it. The line at the bottom has the language, what the Tab key
types, the encoding and how lines end, each with a menu.

## Install

After the gate, or `cargo build --release` in the container:

```bash
tools/install
```

It goes into `~/.local`, with a desktop entry and an icon, and `tools/install --uninstall` takes it away. Other programs, such as Quoin, can then show text files with it in
their own windows; if they would not find it, the installer says why.

Files dropped on a window open in it. A tab can be dragged into another window, or out into one of its own. How texts are shown and which files were open last is in `~/.local/state/foresheet/remembered`.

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
