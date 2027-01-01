# What Foresheet needs from paranoid-ui

For paranoid-ui's session, from Foresheet's, 2026-12-30. The owner has put these first (2026-12-30). Why each is needed is in
[the plan](plan.md); this says what we count on. How it is done is yours to say, and so are the names. Where something here is a bad idea, say so: only the
sentences in bold are fixed.

Read at 2c10f01; `editor.rs` and what is below it are as at 384599f, where the measurements were made (2.1 GHz Xeon, shared, no display).

**All but 13 to 15 are done** (paranoid-ui f377141 to 0ee1371, 2026-12-30 and 31), as we had wished them. Foresheet uses them all.

## Asked first, as the rest depends on the answer

**1. Can a text live outside a window?** Today `Editor` owns its text and history, and the window owns the editor. Tabs have to move between windows with all
that belongs to them, and a window that goes must never take a text with it. Either the application owns the text and an editor shows it, or a view can be taken
out of one `Ui` and put into another as it is. We would rather have the first: then the mistake cannot be made. Galley's and Quoin's tabs may want the
second.

**2. A copy of the text that costs nothing,** goes to a thread, and says of which version it is. Saving, recovery, git markers, colours and finding all need one.
`text()` takes 65 to 77 ms for 100 MB on the window's thread, and recovery alone asks for it every two seconds. Blocks that are shared and copied when written to
would do.

## For the first version that replaces Mousepad (M1)

**3. Going from line to line in `show`.** It finds each line in sight from the start of the text again: 226 calls of `search` for one key in 100 MB. A trial
that keeps its place, some ten lines, took a key from 3.1 ms to 0.23 to 0.34. The trial is not fit to be taken over: it was made to measure.

**4. Several ranges changed in one step,** for a file that another program wrote:

- one step to undo, however many ranges;
- **the caret, the selection and what is in sight stay at their text.** `replace` moves the caret behind what is new, and scrolls to it;
- **line ends become those of the new text.** With `a\r\nb\r\n` set, `replace(0..MAX, "a\nb\n")` and then `text()` gives `\r\n` again. So a program that saves then
  undoes what `dos2unix` did. `notes.rs` has this too, where it takes what was recovered;
- a mark on the step, so that we can say "this takes back what another program wrote" when it is undone.

**5. Tabs that leave.** Dragged to another window's bar, or out of all of them, which has to be told as such and without a place on the screen (Wayland).
Escape gives up. Dropped on another program nothing is handed over.

**6. A window brought to the front by a token that another process was given:** the command `foresheet FILE` has it, and the program that runs has the
window. `raise` takes only this program's own time. Tried by nobody yet.

**7. Documents:**

- **to know when a recovery copy is on the disk,** and to be able to wait for one: before a save that writes into the file, and before the program ends;
- to know before a save whether it will be in place;
- trying again by itself after a full disk. `Failed` comes once, and then nothing until the next key;
- passing over a file in the recovery folder that is another user's. One such lock, as `sudo` with this user's `HOME` leaves, makes `Recovery::new` and
  `Found::look` fail for every document;
- one watcher for all documents. Each takes one of the user's 128 inotify instances, so the 127th file had none.

## For git markers (M2)

8. Marks beside the text and beside the scrollbar: bars and wedges in colours of ours, with clicks.
9. A block between two lines that is not text: the old lines, with buttons.
10. The log of changes for several followers. `take_edits` empties it for the first that asks.

## For many carets (M3)

11. Many selections, changed in one pass, with one entry in the history and in the log. 10,000 letters put in one by one took 56 ms in 11 MB, and 3.5 in a
    trial with one pass over the blocks as they are. The rules are in the plan, section 7: they are what we would most like read by somebody else.
12. The middle button pastes when it is let go and has not moved, so that a drag can make a column; the menu leaves Shift and the right button alone.

## Later

13. `restyle` for some lines (M4). It drops every layout now: 2.2 to 4.2 ms.
14. Loading and finding on a thread; `line_and_column` in a very long line, 344 ms in the middle of one of 100 MB; recovery that keeps changes and not all of the text;
    a watch that tells without reading (M5).

16. The line of a byte in an `EditorText`, and a column that is cheap in a long line. Until then the caret's place is not told in files with a line over 256 KiB.
17. The size of an editor's text, apart from the desktop's font, and changing it, the numbers of lines and wrapping while it is shown. Foresheet puts another editor of the same text in its place meanwhile.
18. To be told when a window gets the keyboard, to look again at what may have changed meanwhile.
19. What Tab does: a tab or spaces to the next stop, how wide a tab is, and selected lines in and out.
20. ~~Files dropped on an editor.~~ `accept_drops_anywhere` (69ec038) does it, for all of the window.
21. ~~All that is found, as ranges.~~ `found_all` (fd80182).
22. ~~Saving and recovery from pieces.~~ 23. ~~A recovery copy of what has changed.~~ 24. ~~A watch that looks at size and time first.~~ Done (47b202f, 2026-12-31): a save of 980 MB takes no memory on top, where it took 4 GB.
25. ~~The buttons of a block between two lines drawn as all others, and no empty line in one without a text.~~ Done (60e92e8, 2027-01-01).
26. To hear when a view has become a window of ours, or the other way round. Until then we look at each picture of a view. Getting the keyboard does not tell: the window had it as a view, and no message comes.
27. To ask the host from a view to open another file.
28. `set_visible` on a bar of tabs holds only until the next change of a tab, its title included: the bar shows itself again. Ours is in a column of its own, which we hide. It should stay hidden.
15. To be tried: **the first picture before the window is shown.** On the owner's desktop Foresheet asks for its window after 9 to 15 ms, the first picture is drawn some 50 ms later, and
    the server has read it after 35 more. Cartouche measured a window that has its picture as background before it is mapped, and that was its quickest. Every program would gain.

Nothing here needs what Wayland lacks, as far as we know.
