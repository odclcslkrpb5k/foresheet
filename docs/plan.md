# Foresheet: plan

Status: **approved by the owner, 2026-12-30** (draft 3, after a red team of four: section 15). M0 is done but for paranoid-ui's word on section 10 and the
trial of the keys. Of M1 there are one program for all commands, tabs, editing, saving,
what other programs write, closing with a question, recovery, finding. Still missing: what section 5 marks so.

A text editor for Linux (X11), in Rust. It replaces Mousepad for small, quick edits, shows what changed in git
as VS Code does, and has Sublime Text's many carets.

The *foresheet* is the rope that controls the foresail, as the mainsheet does the mainsail; and a sheet is what
comes off the press (name: owner, 2026-12-28).

**Who decided what.** "Owner" marks the owner's decisions. All else is proposed, the numbers among them.

## 1. Goals, in order (order: owner, 2026-12-28)

| | Goal | Measure | Target (proposed) |
|---|---|---|---|
| 1 | Never lose text | the program is killed, the disk is full, another program writes the file | at most the last 2 s of typing, 10 s if it never pauses; the file on disk whole, or a copy beside it (section 5) |
| 2 | Quick to open | exec to the first frame with the text, 100 KB, owner's desktop, no Foresheet running | 140 ms median (Cartouche's figure there) |
| | | the same with one running: exec to the tab being there | 50 ms median |
| 3 | Quick to type in | a letter, up to 100 MB, one caret, 2560x1440 | 4 ms at p95 |
| | | Enter, or a key that scrolls | 8 ms at p95 |
| | | typing or deleting with 10,000 carets in 10 MB | 16 ms at p95 |
| 4 | Git markers that are right, and live | section 6 | markers applied to the old text give the new one: always |
| | | a key, or a commit made elsewhere, to new markers, up to 1 MB | 100 ms; 1 s |
| 5 | Large files | 100 MB, in the system's cache: exec to a window; to the text, ready to edit | 200 ms; 1 s |

- **Goal 3 is measured** from the key's event to the frame handed to the X server and copied. The compositor and an
  input method come on top and are not ours. It is measured with all that a user has on: the bar, colours, markers, an open search.
- **100 MB is a large file, and 1 GB extremely rare** (owner). 1 GB has to open, be edited and be saved exactly, without a speed target.
- There is no hurry (owner). A milestone ends when it is right.

**Not planned:** language servers, plugins, a terminal, a project tree, staging and committing, printing, a hex view.

## 2. What exists already

Rust, paranoid-ui with its `Editor`, and its crate for documents. The toolkit's plan for Chase already calls this program
"an application around the same widget". What is missing is built there, by agreement with its session, and not worked around here.

The widget at paranoid-ui 384599f, without a display, on a shared cloud machine (Xeon, 2.1 GHz), window 1000x800. One run, files
probably in the cache; a key is the median of 200:

| | 11 MB | 100 MB | 100 MB in one line | 1 GB |
|---|---|---|---|---|
| Read the file | 22 ms | 251 ms (796 on another run, probably not in the cache) | 216 ms | 2.4 s |
| Load the editor (blocks the window) | 22 ms | 303 ms | 101 ms | 2.5 s |
| A letter in the middle, with layout and paint | 0.28 ms | 3.1 to 3.4 ms | 2.5 ms | 47 ms |
| The same with the fix below | 0.08 ms | 0.23 to 0.34 ms | | |
| Copy the text for a thread | 6 ms | 65 to 77 ms | 51 ms | 775 ms |
| Memory once loaded | 21 MB | 152 MB | 102 MB | 1.5 GB |

- **Why a key is slow:** the widget looks up each line in sight from the start of the file, 226 times a key. A trial of some ten
  lines, which goes from one line to the next instead, made it ten times as fast. Draft 1 blamed something else and
  asked for a tree. A tree is not needed for any goal here.
- **10,000 carets:** letters put in one by one took 56 ms in 11 MB; a trial that makes one pass took 3.5.
- **What is really missing is a copy that costs nothing.** Saving, recovery, markers, colours and finding work on threads, and
  each needs the text. A copy holds up the window for 65 ms at 100 MB.
- **In one line of 100 MB** the widget's `line_and_column` takes 344 ms, which the bar would ask for at each move.

**The first program that shows a file,** measured from outside by `foresheet-probe` (2026-12-30): from the start until the text is on the screen, on Xvfb with xfwm4 and
its compositor, on a shared cloud machine at load 0.5, 10 runs each, taking turns; medians, p95 in brackets, in ms. Mousepad 0.6.1 has its default settings.

| | 100 KB | 11 MB |
|---|---|---|
| Foresheet, which cannot edit yet | 48 (50) | 99 (117) |
| Mousepad | 184 (228) | 477 (506) |
| Mousepad, from a key until it is seen, 40 keys | 25 (26) | 25 (27) |

**On the owner's desktop** (2026-12-30, 20 runs, 100 keys, governor "powersave"), medians in ms, p95 in brackets:

| | 100 KB | 11 MB |
|---|---|---|
| A bare window, which is what the window manager takes | 44 (62) | 26 (57) |
| **Foresheet, which cannot edit yet, until its text is seen** | **123 (152)** | 170 (209) |
| Mousepad | 415 (455) | 605 (646) |
| Mousepad, a key until it is seen | 27 (35) | 25 (37) |

- That was at a load of 1.7 to 1.9. By Foresheet's own clock the X server had the text after 101 ms then, and after 73 at a load of 1.0. **Goal 2 is met,** at the median, and not yet at p95.
- **Its own part until it asks for the window is 9 to 15 ms.** Then come some 50 ms until the first picture is drawn, and 35 until the server has read it, while the window
  manager is at work. Cartouche found that a window whose picture is there before it is shown was the quickest on its host (57 ms in all). Asked of paranoid-ui as something to try.
- **For 11 MB** reading takes 27 ms and the editor 32 more, before the window is asked for. A window first and the text after it would hide both.
- The first three measurements from outside are void for Foresheet (151 to 173 ms): the probe looked for a new window among all that there were, which with 300 others took
  60 ms. Those of Mousepad were hardly changed by it, as its window comes long before its text.

## 3. Decisions

- **One running program has all windows,** since a file opens as a tab in it and tabs move between windows (owner, 2026-12-28).
  The price: a crash takes every window with it. Recovery answers that (Protect). Processes for each window were weighed (Eliminate)
  and cannot give a tab with its history to another.
- **The command is never the program** (section 4).
- **Saving is by Ctrl+S only,** with the recovery file for accidents, as was decided for Galley.
- **No program that a repository names is ever run** (section 6).
- **A failure costs only its own part.** `panic = "unwind"`. Colours, markers and git run on threads that are watched: one that
  panics or takes too long ends that feature for that document, and the bar says so. Texts are never on such a thread, only copies.
- **`unsafe` is forbidden** in every crate, and every dependency gets a row with its `unsafe` counted.
- **Nothing is copied from the Mousepad fork.** Mousepad is GPL and this family is MIT. Its behaviour is used, not its code.

## 4. One program, its windows and tabs

**Opening a file** (owner, 2026-12-28): it becomes a new tab in the window of Foresheet that had the keyboard last, which comes to
the front. If none is running, it starts.

- A file that is open already has its tab selected. Whether two names are one file is asked of the system anew each time, since
  saving puts a new file in the place of the old.
- An untitled tab that nobody has typed in is used.
- `--new-window`; `--wait`, so that git can use Foresheet for its messages.
- **`FILE:LINE:COLUMN`,** as compilers and agents write it. A file that has that very name wins. A name that does not exist opens a new
  document of that name. Pipes and `/dev/fd` are refused by the command, plainly.

**The command only asks.** `foresheet` sends what is wanted and ends. If nobody listens, it starts the program detached: a session of
its own, no terminal, and an environment without any `GIT_*`. Otherwise the first `git commit` would own all windows,
wait for all of them, end them at Ctrl+C, and leave its `GIT_DIR` behind, by which markers were read from the wrong repository (tried).

- **The socket** is in the user's runtime folder, one for each display (`:0.0` is `:0`), held by a lock that the system lets go of when a
  program dies. Two that start at once make one (test). Only this user is answered. Without a runtime folder, or as root, there is no
  sharing: a program of its own.
- **A message** has a limit, is read whole or refused, and is fuzzed. It has: what to open and where, new window or not, wait or not, the
  launch token. Paths are absolute, and bytes. **Answers:** opened, refused with a reason, closed.
- **The window's thread answers, once the tab is there.** A thread of the socket alone would say yes for a frozen window.
- **No answer in 2 s** (15 for one that was just started): the command hangs up and starts a program of its own that says so. The first one looks whether
  the command still waits before it opens anything, so a file is not opened twice. A refused or broken connection means: try for the
  lock again. Tested with a program that is stopped and goes on.
- **Built** (2026-12-30), but for the launch token, which is sent and cannot be used yet (section 10, 5). A command that finds the program running takes 5 ms here.
- **`--wait` ends well only on "closed".** If the program dies it ends with an error, so that git does not commit half a message.

**Tabs** can be dragged into another order, to another window, and out to make a window (owner). By menu and key as well.

- **All of the document moves:** text, carets, scroll position, undo, unsaved changes, markers, recovery, watcher. Nothing is read again.
- The order: it is in the new window before it leaves the old, and no window closes while a drag is on. The toolkit's windows
  own their widgets, so this is a rule with a test (Engineer). A text that no window owns would be Eliminate, and is asked first (section 10).
- A window whose last tab leaves closes. Escape changes nothing. Dropped on another program it makes a window here, and that
  program is given nothing.

## 5. Never losing text

**Built** (2026-12-30) but for three things. Tabs without changes are not offered again after a crash. The differences to another program's text are not shown yet, only mine or theirs. SIGTERM ends the
program without a last copy, so up to two seconds of typing are lost (ten without a pause); at the end of a session the X server goes, and then nothing is.

**On a slow disk** (2027-01-01) all tests with a screen were run with each `fsync` held up by 250 ms, by `strace -f -e inject=fsync,fdatasync:delay_enter=250000`. That found a test that did not wait for the whole of a recovery copy, and a program
that ended when its first file took longer than 10 s to read.

**Unsaved** is a fact of the document: the text was changed, or its file is gone or not readable any more. The widget knows only the
first. It decides the title, the question at closing, and recovery.

**Closing** (owner, 2026-12-30):

- A tab with unsaved changes asks: save, discard, cancel. A window asks once, with a list. Closing waits for a save that
  is under way, and does not close if that fails.
- Logging out, SIGTERM and losing the X server ask nothing: every unsaved text is written to recovery before the program ends, and
  offered at the next start.
- After an ordinary end nothing is opened again. After a crash everything is, tabs without changes too: a session file for each running
  program, with a lock like recovery's, has windows, tabs, places and carets.

**Another program wrote the file:**

- **Nothing unsaved here:** the new text is taken at once, exactly, its line ends too, as differences in one step to undo. Caret and view stay.
  After it, our text is the file's, byte for byte (test). With `replace` alone it was not: a file changed from CRLF to LF was
  saved as CRLF again (tried).
- **Going back past such a step** takes away what the other program wrote. The bar says so, and the next save asks.
- **Unsaved changes here:** a bar offers the differences, mine, or theirs. Ctrl+S asks before it replaces what somebody else wrote.
- **Deleted, renamed, or no text any more:** the text stays, and is unsaved.

**Saving:**

- In one step, by the document crate. Where that cannot be (a second name, another owner, a folder that may not be written in),
  it writes into the file, and 1 of 25 programs killed then left half of each (tried). So: **first a recovery copy that is
  known to be on the disk, then the write.**
- Save As, onto a file open in another tab: refused, and that tab is shown.

**Recovery:**

- When it does not work, a bar stays until it does. After a full disk it is tried again by itself.
- One file of another user's in its folder must not end it for all documents, as it does today (tried).
- Over 16 MB only the changes since the last save should be kept, and not the whole text each time.
- A file over 16 MB that changes is announced and read when asked for: a growing log would be read all the time.
- **Watching** takes one of the system's 128 watches for each file today, so the 127th open file had none (tried). One for all is asked for.

## 6. Git markers

**Compared with `HEAD`** (owner). A green bar for added lines, a blue one for changed ones, a red wedge where lines are gone, in the gutter and
beside the scrollbar (owner). The shapes differ, so colour is not the only sign. Better than the fork:

- they follow each key, before saving;
- the old text opens in the document, below the line, with the words that changed; it can be copied, or put back as one step to undo;
- keys for the next and the previous change.

**Built** (2026-12-30), but for these:

- The old text (2026-12-31) stands in the document, below the lines that are in its place now, or above them if those are more than 15: nobody would see it there. The words that are others are marked in it, but if hardly any
  are left, and not in the new text. Of more than 200 lines or 32 KiB the start is shown, and how much more there is. Its buttons put it back ("Revert"), go to the change before and the next, and close it. It has no colours of code.
- That only the line ends or the encoding differ is not said.
- `reftable/` is followed, and not tested.

A comparison belongs to the text and the commit that it was made of. The old text is put back only into that very text, or lines typed meanwhile could be replaced (test).
Measured with strips of our own in the place of the editor's marks (e4bb971), by `foresheet-probe` under Xvfb and xfwm4 with a file of 20,000 lines, in git and not (cloud machine, Intel(R) Xeon(R) Processor @ 2.30GHz, 4 cores, nothing else of ours running; its load was not
noted). To open, 15 times each: median 43.6 and 43.5 ms, p95 50.5 and 50.5. A key, 40 times each: median 25.6 and 25.6 ms, p95 26.7 and 26.8.

### What is shown for which file

| File | Markers |
|---|---|
| In `HEAD` | the differences |
| In the index, not in `HEAD`; renamed | all added, as `git diff HEAD` has it |
| Untracked, ignored, no commit yet, bare repository, inside `.git` | none; the bar says "not in git" |
| Only line ends, or only the encoding, differ | none, said once in the bar |
| `working-tree-encoding` | the old text is read as UTF-8, and compared |
| Git LFS, a filter, `ident` | none, with the reason |
| A link | those of the file it leads to |
| Over 5 MB here or in `HEAD`, or too different to work out in time | none, with the reason |

The fork shows an untracked file as all added. Here it shows nothing, like `git diff`, and `check-ignore` is not needed (Eliminate).
Wrong markers are worse than none.

### Asking git

A repository's own configuration can name programs, and opening one file of an unpacked archive is enough. Tried on git 2.43:
`cat-file --filters` ran a filter, `check-ignore` and `ls-files` ran `core.fsmonitor` (the fork calls the first two), and a repository that
says it is a *partial clone* with an object missing had even `cat-file blob` run a program, and reach the network. So one function makes every call
(Eliminate), and it always:

- runs only `rev-parse`, `cat-file` with an object's number, and `check-attr`, never with `--filters`;
- passes `--no-pager -c core.fsmonitor=false -c core.bigFileThreshold=...`;
- **makes the environment from nothing:** `PATH`, `HOME`, `XDG_CONFIG_HOME`, `LC_ALL=C`, `GIT_NO_LAZY_FETCH=1`, and `GIT_ALLOW_PROTOCOL` empty. Either of the
  last two stopped the partial clone; an old git may not know the first;
- goes by the file's real folder and `HEAD:./name`, and gives up if the work tree git names does not hold the file;
- has 2 s, a limit on what it reads, no input, and a process group of its own that is ended whole. A pipe in the place of `.gitattributes` held git for
  ever, and 8.5 MB of repository gave a file of 2 GB (tried). The size is asked for before the contents.

The gate has a repository with a trap for each of these, one for each way git can fetch included (Engineer).

### The difference

- **Our own, in `changes`:** safe Rust, from the published algorithms and not from git's code, which is GPL. `imara-diff` was the first candidate. It
  cannot be stopped (two files of 4 MB with many equal lines were not done in 40 s), and has `unsafe` that hostile text would drive, in the
  process that holds every unsaved text.
- It looks at the clock as it works. Only the newest text counts, one runs at a time for a document, and for a key only the lines between what is equal at
  the start and at the end are compared.
- **How it is judged** (owner, 2026-12-30): the markers applied to the old text give the new one, always (property test). And the marked lines are the same as with
  `git diff --no-ext-diff --no-textconv --text -U0 --diff-algorithm=histogram` in 99% of the files, never with more than twice as many lines.
- **Built, and measured** (2026-12-30) by `crates/changes/examples/agree.rs` on the 4,025 files that the latest commits of the owner's nine repositories changed: the same lines in
  **99.47%**, in no file more lines than git. Where they differ, both are right, and the lines are another of two equal blocks. A file took 50 microseconds (median; p99
  0.9 ms, most 7.7). By `examples/large.rs`, on a 2.1 GHz Xeon: one line changed in 1 MB 1.6 ms, in 5 MB 9.5, in 100 MB 157; every tenth line changed in 1 MB 15 ms, in 5 MB 160.
  That is without the time to copy the text and to draw.

### Commits made elsewhere

Looked at again when a window gets the keyboard. Folders are watched, since git replaces files: `HEAD`, its log, the branch's own reference, the packed ones, `reftable/`, and the attributes. With logs
switched off only the branch's reference changes; with `reftable` only that folder does (tried).
Worktrees and submodules are tests.

## 7. Many carets, as in Sublime Text

**Built** (2026-12-31). The editor of paranoid-ui has the carets, and types, copies and undoes at each (0ee1371). What makes several of one is in the app's `carets.rs`: it takes a text and what is selected, and gives back what is to be
selected, so all of it is tested without a window. Otherwise than planned:

- **All that are the same is Ctrl+Shift+D as well,** as Xfce opens its application finder with Alt+F3. Alt+Shift+Up and Down are not in the menu, and neither is what the mouse does.
- **Alt+Enter** shows the old text of a change, unless the bar for finding is open.
- More than 10,000 are refused with a notice that offers to replace instead.
- None of it was compared with Sublime Text itself yet: it was not on the owner's desktop. The keys marked 2 are still from memory.

The colours follow at each caret, and between two nothing flickers: 0.2 ms for 100 carets in 3,000 lines, 19 ms for 10,000 in 100,000 (one run each, a cloud machine, 2.3 GHz, without a display).

| Keys | Does | |
|---|---|---|
| Ctrl+D | the word, then the next that is the same | 1 |
| Ctrl+K Ctrl+D | leaves this one out and goes on | 2 |
| Alt+F3 | all that are the same | 1, 3 |
| Alt+Enter while finding | all that are found | 2 |
| Ctrl+Shift+L | a caret for each selected line | 1 |
| Alt+Shift+Up, Down | another caret above, below | 1, 3 |
| Ctrl+click, Ctrl+drag | another caret, another selection | 2 |
| Shift+right drag, middle drag | a column | 2 |
| Ctrl+U | takes back the last change of the carets | 1 |
| Escape | one caret | 2 |

1: found in Sublime's or its community's documentation. 2: from memory. 3: Xfce may take it for itself (Alt+F3 is its application finder,
from memory). All are tried in M0, in Sublime and on the owner's desktop. Each is in the menu too, and one that never arrives gets another key.

The rules are what makes it the standard:

- **Each caret's change is worked out on the text before the key,** and all are made in one pass. Ranges that overlap are united; what is done to lines is
  done to each line once. Tabs as spaces go by the column that results.
- **Overlapping selections become one,** and so does a caret that touches a selection. Two selections that only touch stay two, or "all that are the
  same" in `aaaa` would be one. The later made gives the direction.
- **Undo** goes by words typed, as with one caret, as long as the carets are the same ones, and brings them back. One key is never two
  steps. A step's true size counts against the limit.
- **Up and Down** keep the column of each caret for itself.
- **Copying from N and pasting into N** gives each its own, also when N lines come from another program. Otherwise each gets all. Other programs
  get them joined by line ends. A caret that selects nothing copies its line.
- **An input method** shows what is being written at one caret, and types it at all.
- **At most 10,000 carets.** "All" beyond that says so and offers to replace instead: 100 MB have millions of an `e`.
- The test's model does this on a plain string, and compares text, carets, undo and redo.

Moving 10,000 carets up or down lays out as many lines, some 20 to 30 ms. That has no target, and is measured in M3.

## 8. Colours for code

**Built** (2026-12-31), in `crates/colors` and the app's `colors.rs` and `look.rs`.

- **Grammars** are those that Galley ships, by `syntect`: bat's, without those whose licences do not allow it, and one of our own for INI. A copy of Galley's build script and list of licences; a crate for both would be better.
- **A thread for each file reads** as far as the text was seen, and 400 lines more. If one goes far down, what is seen is read first as if the text began there, and put right later.
- **After a key** it goes back to the state before the line, which is kept for every 32nd, and stops as soon as a state is what it was. That was wrong in four ways, one after the other, which a property test found (whatever is
  changed and however little is read in between, it is as if the text had been read anew). Now states from before a change and those from after it are in two maps and cannot be taken for each other (Eliminate).
- **The table of colours goes along with each change at once,** when the editor asks for a line's looks. So nothing flickers until the thread has read again.
- **Limits:** a text over 4 MB is plain, and so is a line over 4 KiB. A grammar that takes far longer than others is given up, and the tip at the language says so.
- **Tried** with `crates/colors/examples/read.rs` on the 2,200 files of ten of the owner's repositories that have a language, 22 MB: none failed. Rust takes 2.2 ms for a KiB, TypeScript 10, and the slowest line of all 101 ms.
- **Measured** by `foresheet-probe` under Xvfb and xfwm4, a file of 105 KiB as Rust and as plain text (cloud machine, 4 cores, load 0.9). Until it looks as at rest, colours and all, 15 times each: median 77.7 and 44.9 ms, p95 94.4 and
  50.3; the text without colours is there as early as in the plain one. A key, 40 times each: median 25.1 and 25.3 ms, p95 25.9 and 26.1.

**The background** is the user's to choose (owner, 2026-12-31), for texts alone: the window stays as in all programs. All other colours follow from it: letters and code have a contrast of 4.5 to it, marks 3 (WCAG 2, AA; a test goes through 1,536
grounds). There is one colour for light grounds and one for dark for each kind of thing, and it is moved to black or white until it can be read.

## 9. What Mousepad has

| | |
|---|---|
| Kept | new, open, save, save as, save all, reload; recent files; dropping a file in; tabs and detaching; find and replace; go to line; line numbers; wrapping; tabs or spaces, found from the file; encodings; line ends; text size; the desktop file with its types |
| Left out | printing, plugins, spell checking, its colour schemes (the toolkit's themes follow the desktop) |

**The menu** (owner, 2026-12-30) is one button at the left of the status bar, with everything in one short list; no menu bar and no window of settings. Cut, copy and undo are in the text's own menu. What
the status bar shows is to be changed there: encoding, line ends, indentation.

**A document and the window around it are two things** (owner, 2026-12-30), so that a document can be shown in another program, such as Quoin, and be the same there:

| The document's (`pane.rs`) | The window's (`window.rs`), or the host's |
|---|---|
| the text, the notice above it, finding, the status bar with the menu | tabs, title, closing, which files are open |
| save, save as, reload, find, go to line, how it is shown | new, open, recent files, save all, moving and closing tabs and windows |

A pane is built in any container of any window, and its messages name the file and not a window. Its menu without the window's part is whole (test). Tabs are there with one file too, or no tab could be dropped on them.

**In another program's window** (owner, 2027-01-01). The contract is paranoid-ui's `docs/embedding.md`. A host starts `foresheet --embedded` with a line as its standard input, and a
document is shown there as one more window of ours, with nothing around it.

- **One program has the views too** (owner, 2027-01-02), so that a file has one place: in a window of ours or in a host's, and who asks for it a second time brings that forward. `--embedded` hands the line on over the socket of section 4, or starts the program
  and hands it that. **The line goes only with the word to go on,** after "I am here": unread with a frozen program it would look served, and two would serve it some day (Engineer; test). If the program is frozen, or older and knows nothing of
  lines, or there is none for root, `--embedded` serves it itself, and then a file can be open twice.
- **Measured** under Xvfb and xfwm4 (cloud machine, 4 cores, load 0.6, 12 times each; from the start of `foresheet-host`, a debug build, to the file's name in its title): served by itself 94 ms at the median and 101 at the most, handed to a program
  that is started for it 92 and 99, and to one that runs 57 and 68.
- **One end for all:** a crash ends all windows and views. What is unsaved is recovered, as ever. No file of a command goes into a host's window.
- **What is unsaved outlives the host:** the view becomes a window of ours, with its tabs and the question over it (test, with a host that is killed). What we know decides, and not what the host was told.
- **Closing asks as a window does, and throws nothing away before the view is gone** (2027-01-02). "Discard" is only a mark: another tab of the host may yet say no, and then the text is still there and goes on. A further change, or being asked
  again, takes the mark away. "Save" is a yes only once it is on the disk, and a save that fails is a no. Each has a test, and so has a host that dies between two answers.
- **What was not saved the last time** is shown if it is the file that was asked for. All else stays for the next start with windows.
- **No file is opened in a view.** With Ctrl+O the host is asked to open it, one each time, and if it does not, a window of ours does.
- **A view moves to another window of its host, or to another host,** with its text, undo, carets and what is unsaved (8d1d5b9; test). Nothing of it is ours. Input methods write there too.
- **Taken out of its host, it is a window like all others** (owner, by Quoin's session, 2027-01-02; d2f9ee3, test): the tab is dropped on no window, nothing is closed, and so nothing is asked. `foresheet FILE` opens in it, and tabs go between it and others.
- **Host and Foresheet are updated one at a time,** and so are of different age. On 8d1d5b9 that ended each view (2027-01-02, found by Quoin's session and not by us, as our host was always built with us); from ad4c429 on they get along.
  Before another commit of paranoid-ui is pushed, the tests in `embedded.rs` run with the host of the last push and this Foresheet, and the other way round (Administer). Only what the older one cannot know may fail.
- **Not there yet:** a file that is dropped on a view opens nowhere.
- **Hosts find us by an entry** (owner, 2027-01-02) that `tools/install` writes, for `~/.local` only, after Quoin's session had tried all of this in a tab. A host passes over an entry without a word to the user if others may write to its folders, so the
  installer looks for ours with the host's own code, and says what is wrong (Engineer).

`foresheet-host`, in `crates/probe`, is the host of the tests.

The bar at the bottom: line and column, carets, encoding, line ends, indentation, branch, and why something is not there. In lines over 64 KiB the
column is shown as "far".

**What the Tab key types** (2026-12-31) is found from the file: tabs if more lines begin with one than with spaces, or the most common step by which a line is further in than the one before. Where the file does not show it, it goes by the
language: tabs for plain text, makefiles and Go, two spaces for YAML, JSON, shell scripts, the web and some others, and four for the rest. Tried on 1,647 files of the owner's repositories: right for each
language, 1,189 of 1,189 Rust files that show it among them. The user can say otherwise for a file. A tab is shown four letters wide, or as the user says for all. Not there:
turning a file's tabs into spaces, and `.editorconfig`.

**Large files** (2026-12-31) may have 2 GiB. What the editor does not take is refused before it is read, plainly, as a save would cut the file.

- **A window is there at once** and says what is being read, from 8 MB on; so does what was not saved the last time. Who closes that window wants the file no more.
- **Memory is asked for first.** Opening takes the most: twice the size of a file and some 97 bytes for each line (50 million empty lines: 4.9 GB). If that and a margin is more than the system has free, the file is refused, as the system would end the
  program with all that is open in it (Engineer). Saving takes none on top, as paranoid-ui writes the text as it comes (47b202f).
- **Without colours over 4 MB and without marks over 5,** and the table of colours is not kept for them: it was made anew for each line at each key.
- **A recovery copy has only what was changed** since the one before, from 1 MiB on: a letter in 980 MB was 113 bytes, and the first copy is all of it.
- **Letters typed into the bar for finding** take 0.12 to 0.18 s each at 98 MB, if there is little to be found (its list, 14).

Measured by `foresheet-probe` under Xvfb and xfwm4 (cloud machine, 2.3 GHz, 4 cores, files in the cache, load not noted). 98 MB in 2 million lines, 7 times: a window after 17.8 ms, the text after 559 ms at the median and 610 at p95. A key, 40 times: 25.2 and
26.6 ms, in 100 MB of one line 25.2 and 26.7; in a small file it is 25 and 26, so all of that is the compositor's. 980 MB in 20 million lines, once (2027-01-01): open after 5.5 s, 2.2 GB
of memory and 3.8 at the most, two letters in the middle, saved in 4.3 s, and the file was right to the byte.

## 10. Asked of paranoid-ui

In full, with what each has to do: [toolkit-needs.md](toolkit-needs.md). For its session to review. It is more than draft 2 said.

| | What | For |
|---|---|---|
| 1 | **A text that can be shared:** a copy that costs nothing, goes to threads, and has its version; blocks shared and copied when written to. And: can a text live outside a window? Asked first, as all else rests on it | M1 |
| 2 | **Going from line to line** in `show`, in place of 226 searches (ten lines, tried) | M1 |
| 3 | **Several ranges in one step,** with caret and view kept, line ends as given, and a mark on a step that another program caused | M1 |
| 4 | **Tabs that move between windows, and out.** `TabBar` changes the order only, and `Ui::remove` destroys | M1 |
| 5 | **Raising a window by a token given to another process.** `raise` takes only its own | M1 |
| 6 | Documents: a copy that is known to be written, one that is waited for, trying again after a full disk, passing over another user's files; whether a save will be in place; one watcher for all | M1 |
| 7 | **Marks in the gutter and beside the scrollbar,** with clicks. **A block between two lines** that is not text | M2 |
| 8 | **Changes for several followers,** by version. `take_edits` serves one | M2 |
| 9 | **Many carets,** with one entry in the log for one key; pasting with the middle button when it is let go, so that it can also drag | M3 |
| 10 | `restyle` by lines | M4 |
| 11 | Loading and finding on threads; columns in very long lines; recovery by changes; watching without reading | M5 |

Galley uses the same widget: what changes for it is said to its session. `program.last_used()` is there already.

## 11. Layout and gate

From the standard's Rust starter: exact pins, offline gate in a container, planted bugs, panic inventory, test floor.

| Crate | Is |
|---|---|
| `app` | windows, tabs, keys, messages, the session file |
| `changes` | the difference between two texts. No files, no git. Fuzzed |
| `git` | the only one that starts git |
| `colors` | what the parts of a program's text are, by grammars. No thread, no window |
| `instance` | the command's side, the lock, the socket and its messages. Fuzzed |
| `colours` | grammars, on a thread |
| `probe` | measures editors from outside, and shows ours in a window of its own. For tests, given to nobody |

Tests drive the program through `Ui` without a display. Under Xvfb, with a window manager: tabs between windows, two starts at once, a stopped
program, kill, SIGTERM, a lost X server, a full disk, other programs' writes, commits made elsewhere.

## 12. Milestones

Each from M1 on ends with a program that can be used.

| | What | Done when |
|---|---|---|
| M0, done but for the keys | Repository and gate. Sublime, Mousepad and our keys tried on the owner's desktop. Section 10 agreed. A program that opens one file, for goal 2 | the targets are replaced by measured ones |
| M1 | **Replaces Mousepad:** sections 4, 5 and 9, with `changes` and `instance` | goals 1 and 2, goal 3 for one caret up to 64 MB; and the owner has used it for a week and does not go back |
| M2, usable, see "Built" in section 6 | Git markers | goal 4, and every line of the table in section 6 has a test |
| M3, usable, see "Built" in section 7 | Many carets | goal 3 for many carets, and every rule in section 7 has a test |
| M4, done but for the time to open with colours | Colours | goals 2 and 3 still met |
| M5, usable, see "Large files" in section 9 | Large files | goals 3 and 5; 1 GB opened, edited and saved exactly |

## 13. Risks

- **M1 waits for paranoid-ui** more than it seemed: items 1 to 6. The owner has put them first (2026-12-30), and Chase, which was before them in its queue,
  has been built meanwhile.
- **Start-up is mostly not ours.** Of Cartouche's 140 ms most is the window manager, and the toolkit's first picture took about
  100 ms on the owner's laptop, for reasons not known. M0 finds out before anything rests on it.
- **One crash ends all windows** (section 3).
- **Our own difference** is code that others have already written. It is small, and the price of being able to stop it.
- **It grows into an IDE.** The list in section 1 is there to say no with.

## 14. Decided with the approval (owner, 2026-12-30)

1. **Closing with unsaved changes** asks, as Mousepad does.
2. **Markers** are always correct, and the same lines as git's in 99% of files.
3. **In paranoid-ui, what Foresheet needs goes first.**

## 15. Red team

Draft 2 was read on 2026-12-28 by four reviewers who had not written it, three of them with trials: losing text, git and security, speed, and coherence. They
made 58 findings, some of them the same. The author repeated five of those that mattered most, marked *; all held.

| Draft 2 said | Found |
|---|---|
| With `fsmonitor` off, git runs nothing | * A partial clone ran a program. Found by two of them |
| A key is slow because all blocks are walked; carets need a tree | * It is 226 searches for a key; ten lines cure it |
| Another program's text is "applied as differences" | * Line ends came back wrong at the next save |
| | * And it took a step for each range, not one for all |
| The first `foresheet` becomes the program | * It would keep `git commit` waiting, and git's environment gave the wrong repository's text |
| A document belongs to the program, not to a window | Not possible with the toolkit, and not asked for |
| M1 needs one thing of the toolkit | Six |
| 0 lines different from `git diff`, by `imara-diff` | 1.7% of files differ, and it cannot be stopped |
| Colours up to 10 MB | 28 s |
| Nothing | Closing, Save As, the session file, untracked files, limits for git, threads that fail |

Not tried by anybody: a real display, power loss, network drives, `sudo`, sparse checkouts, a rebase under way.
