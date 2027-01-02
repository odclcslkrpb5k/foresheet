# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

target=crates/instance/src/target.rs
main=crates/app/src/main.rs
program=crates/app/src/program.rs

plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/instance/Cargo.toml; }
plant_short_git_commit() { sed -i 's|^proptest = .*|proptest = { git = "https://example.invalid/proptest", rev = "0123456" }|' Cargo.toml; }
plant_forgotten_crate() { sed -i '/^foresheet-instance$/d' tools/panic-crates.txt; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/app/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$main"; }
plant_unexplained_constant() { sed -i '/^\/\/\/ The longest file/d' crates/app/src/file.rs; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$main"; }
# shellcheck disable=SC2016 # the variable is for the planted script
plant_unquoted_variable() { sed -i 's|^copy=.*|copy=$PWD/.cache/deny; ls $copy|' tools/deny; }
plant_script_not_executable() { chmod -x tools/deny; }
plant_stale_plant() { sed -i 's/use std::ffi::OsStr;\$/use std::absent;$/' tools/plants.sh; }
plant_unformatted() { sed -i 's/^use std::ffi::OsStr;$/use   std::ffi::OsStr;/' "$target"; }
plant_unwrap() { sed -i 's/number.strip_prefix(b":")?/number.strip_prefix(b":").unwrap()/' "$target"; }
plant_unsafe_block() { printf '\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$target"; }
plant_unchecked_sum() { sed -i 's/start.saturating_add(within)/start + within/' "$target"; }
plant_manifest_warning() { sed -i 's/^publish.workspace = true/&\nplanted = true/' crates/app/Cargo.toml; }
plant_refused_licence() { sed -i 's/^allow = \["MIT", /allow = [/' deny.toml; }
plant_dev_dependencies_unseen() { sed -i '/dev-dependencies\\\]/d' tools/deny; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$target"; }
# In the release build alone, which is the one panic-sites reads: the tests would catch it first.
plant_new_panic() { sed -i 's/^    let colon = word.iter()/    #[cfg(not(debug_assertions))]\n    let _ = word.split_at(3);\n&/' "$target"; }
# shellcheck disable=SC2016 # the backquotes are the table's
plant_unexplained_dependency() { sed -i '/^| `proptest`/d' docs/dependencies.md; }
plant_existing_name_loses() { sed -i 's/split(word.as_bytes()).filter(|_| !is_there(whole))/split(word.as_bytes()).filter(|_| !is_there(whole) || !word.is_empty())/' "$target"; }
plant_sign_is_a_number() { sed -i 's/number.iter().all(u8::is_ascii_digit)/number.iter().all(|c| c.is_ascii_digit() || *c == b'\''+'\'')/' "$target"; }
plant_column_behind_return() { sed -i "s/line.strip_suffix('.r')/line.strip_suffix('x')/" "$target"; }
plant_endless_loop() { sed -i 's/^    let is_name = /    while std::hint::black_box(true) {\n        std::hint::spin_loop();\n    }\n&/' "$target"; }
plant_never_shown() { sed -i 's/if let Some(mut steps) = self.until_shown.take() {/if let Some(mut steps) = self.until_shown.take().filter(|_| false) {/' "$program"; }
plant_wrong_status() { sed -i 's/ExitCode::FAILURE/ExitCode::from(3)/' "$main"; }
plant_lost_test() { sed -i '/^fn a_place_is_a_byte_of_the_text/,/^}/d' crates/instance/tests/target.rs; sed -i 'N;/^#\[test\]\n$/d;P;D' crates/instance/tests/target.rs; }
plant_blank_window_is_done() { sed -i 's/^const PER_THOUSAND: usize = 2;/const PER_THOUSAND: usize = 200;/' crates/probe/src/screen.rs; }
plant_long_texts_from_the_front() { sed -i 's/^const LONG: usize = 4096;/const LONG: usize = 1 << 40;/' crates/changes/src/histogram.rs; }
plant_patience_not_asked() { sed -i 's/if (self.goes_on)() { Ok/if (self.goes_on)() || self.steps == 0 { Ok/' crates/changes/src/lib.rs; }
plant_block_with_the_brace_before() { sed -i 's/^const NOT_AFTER_EMPTY: i64 = 20;/const NOT_AFTER_EMPTY: i64 = 0;/' crates/changes/src/slide.rs; }
plant_common_line_lost() { sed -i 's/side.start.saturating_add(before)/side.start/' crates/changes/src/lib.rs; }
plant_all_windows_looked_through() { sed -i 's/for &window in self.new.borrow().iter() {/for \&window in \&self.x.query_tree(self.root)?.reply()?.children {/' crates/probe/src/screen.rs; }
plant_frozen_window_opens_later() { sed -i 's/= word(&stream, PATIENCE.saturating_mul(2))?;/= word(\&stream, PATIENCE).unwrap_or((GO_ON, None));/' crates/instance/src/server.rs; }
plant_wait_ends_well_on_death() { sed -i 's/match answer(&self.0, None)? {/match answer(\&self.0, None).unwrap_or(Answer::Closed) {/' crates/instance/src/client.rs; }
plant_gits_variables_kept() { sed -i 's/starts_with(b"GIT_")/starts_with(b"GIT_DIR=")/' crates/app/src/command.rs; }
plant_terminal_kept() { sed -i '/^pub(crate) fn listen()/,/^}/s/^    leave_session();/    if false {\n        leave_session();\n    }/' crates/app/src/program.rs; }
plant_same_file_twice() { sed -i 's/^    one == other || file(one)/    one == other \&\& file(one)/' crates/app/src/program.rs; }
plant_two_programs() { sed -i 's/match lock.try_lock() {/match lock.try_lock_shared() {/' crates/instance/src/place.rs; }
plant_others_can_write() { sed -i 's/& 0o022 == 0/\& 0o400 != 0/' crates/instance/src/place.rs; }
plant_saved_over_theirs() { sed -i 's/let result = document.save(&copy, encoding, over);/let over = if over == Over::Nothing { over } else { Over::Whatever };\n                &/' crates/app/src/file.rs; }
plant_closed_without_asking() { sed -i 's/^        if unsaved.is_empty() {/        if unsaved.len() < 9 {/' "$program"; }
plant_gone_is_no_loss() { sed -i 's/self.text.is_changed() || is_other || self.disk == Disk::Gone/self.text.is_changed() || is_other/' crates/app/src/file.rs; }
plant_going_back_saves() { sed -i 's/^        if self.disk == Disk::HasLater {/        if self.end == End::OnceSaved \&\& self.disk == Disk::HasLater {/' crates/app/src/file.rs; }
plant_line_ends_of_before() { sed -i 's/^\( *\)let compared = Compared {/\1let ends = if edits.is_some() { copy.line_ends() } else { ends };\n&/' crates/app/src/file.rs; }
plant_no_recovery_copy() { sed -i 's/^            recovery.changed();/            recovery.clear();/' crates/app/src/file.rs; }
plant_not_offered_again() { sed -i 's/^    let left = found.map(|found| found.left).unwrap_or_default();/    let left = found.map(|found| found.left).filter(Vec::is_empty).unwrap_or_default();/' "$program"; }
plant_saved_while_it_asks() { sed -i 's/^    fn write(&mut self, keep: impl Fn() -> KeepAlive) {/&\n        if let Some(Notice::Theirs { theirs, .. }) = \&self.notice {\n            self.over = Over::Version(theirs.version);\n        }/; s/} else if let Some(Notice::Theirs { theirs, .. }) = &self.notice {/} else if let Some(Notice::Theirs { theirs, .. }) = \&self.notice\n            \&\& self.end == End::OnceSaved\n        {/' crates/app/src/file.rs; }
plant_moved_tab_not_told() { sed -i 's/^        if let Some(new) = self.tab_of(id).map(|tab| tab.id) {/        if let Some(new) = self.tab_of(id).map(|tab| tab.id).filter(|new| *new == tab) {/' "$program"; }
plant_nothing_kept_at_the_end() { sed -i '/^    fn drop(&mut self) {/,/^    }/s/self.files.values() {/self.files.values().filter(|file| file.is_blank()) {/' "$program"; }
plant_failed_name_stays() { sed -i 's/(self.document, self.over, self.watch) = (document, over, watch);/(self.over, self.watch) = (over, watch);\n            drop(document);/' crates/app/src/file.rs; }
plant_window_in_documents_menu() { sed -i 's/^    if around.is_some() {/    if around.is_some() || has_name {/' crates/app/src/pane.rs; }
plant_copy_not_waited_for() { sed -i 's/let about = if !has_copy /let about = if has_copy /' crates/app/src/file.rs; }
plant_git_fetches() { sed -i '/GIT_NO_LAZY_FETCH/d; /GIT_ALLOW_PROTOCOL/d' crates/git/src/command.rs; }
plant_git_filter_ignored() { sed -i 's/b"unspecified" | b"unset"/b"unspecified" | b"unset" | b"trap"/' crates/git/src/lib.rs; }
plant_git_waited_for() { sed -i 's/^const PATIENCE: Duration = Duration::from_secs(2)/const PATIENCE: Duration = Duration::from_secs(12)/' crates/git/src/command.rs; }
plant_save_taken_for_commit() { sed -i 's/(!folder.is_users || \*is_attributes)/(!folder.is_users || !*is_attributes)/' crates/git/src/follow.rs; }
plant_put_back_into_another_text() { sed -i 's/(found.of.number() == text.number())/(found.of.number() <= text.number())/' crates/app/src/changed.rs; }
plant_commit_not_heard() { sed -i '/^            Message::Git(folders)/,/^            }/s/file\.ask_git();/file.put_back(usize::MAX);/' "$program"; }
plant_outdated_state_trusted() { sed -i 's/let is_all_read = self.at == self.end;/let is_all_read = self.at <= self.end;/' crates/colors/src/reader.rs; }
plant_grammar_not_allowed() { sed -i '/^SSH Config\t/d' crates/colors/grammars-excluded.txt; }
plant_colours_too_faint() { sed -i 's/^const FOR_LETTERS: f64 = 4.5;/const FOR_LETTERS: f64 = 3.0;/' crates/app/src/look.rs; }
plant_colours_left_behind() { sed -i 's/tokens.push(Token { start: from, end: to, ..\*token });/tokens.push(Token { start: from, end: from.saturating_add(1), ..*token });/' crates/app/src/colors.rs; }
plant_far_lines_wait() { sed -i 's/^const FAR: usize = 400;/const FAR: usize = 4_000_000;/' crates/app/src/colors.rs; }
plant_marks_not_shown() { sed -i 's/changes.iter().map(|change| mark/changes.iter().skip(99).map(|change| mark/' crates/app/src/pane.rs; }
plant_keyboard_left_on_button() { sed -i '/^        \/\/ Afterwards the keyboard/,/focus/d' crates/app/src/pane.rs; }
plant_encoding_not_saved() { sed -i 's/let is_other = self.encoding != self.saved_encoding \&\& self.document.is_some()/let is_other = self.is_guess/' crates/app/src/file.rs; }
plant_dropped_elsewhere() { sed -i 's/self.open_paths(files, failed, from);/self.open_paths(files, failed, from.filter(|_| false));/' "$program"; }
plant_indent_not_found() { sed -i 's/let own = self.chosen_indent.or(self.found_indent);/let own = self.chosen_indent;/' crates/app/src/file.rs; }
plant_indent_not_told() { sed -i 's/editor.set_indent(indent)/editor.set_indent(spaces(2))/' crates/app/src/pane.rs; }
plant_part_of_a_word_is_same() { sed -i 's/let is_word = same(&self.by_word, all);/let is_word = false;/' crates/app/src/carets.rs; }
plant_taken_twice() { sed -i 's/all.get(next).is_none_or(|one| one.bytes().start >= bytes.end)/all.get(next).is_none_or(|one| one.bytes().start >= bytes.start)/' crates/app/src/carets.rs; }
plant_carets_not_noted() { sed -i 's/self.past.borrow_mut().note(editor.shared().number(), all);/self.past.borrow_mut().note(editor.shared().number(), all.into_iter().take(1).collect());/' crates/app/src/pane.rs; }
plant_found_not_selected() { sed -i 's/if !tab.pane.is_finding() {/if tab.pane.is_finding() {/' "$program"; }
plant_between_carets_changed() { sed -i 's/^    Some(places)$/    Some(places).filter(|all| all.len() < 2)/' crates/app/src/colors.rs; }
plant_all_words_marked() { sed -i 's/is_gone.saturating_mul(5) > letters(old)/is_gone.saturating_mul(3) > letters(old)/' crates/changes/src/words.rs; }
plant_old_text_buttons_mixed() { sed -i 's/("Revert", Do::PutBack)/("Revert", Do::HideChange)/' crates/app/src/pane.rs; }
plant_old_text_lost_by_typing() { sed -i 's/file.changed.old(change) == shown.old/file.changed.now(change) == shown.old/' crates/app/src/pane.rs; }
plant_old_text_unreadable() { sed -i 's/contrast(behind(\*shade), text) >= FOR_LETTERS/contrast(behind(*shade), text) >= 1.0/' crates/app/src/look.rs; }
plant_old_text_too_long() { sed -i 's/take(MOST_LINES)/take(MOST_LINES.saturating_mul(9))/' crates/app/src/pane.rs; }
plant_large_file_without_window() { sed -i 's/^const LARGE: u64 = 8 << 20;/const LARGE: u64 = 8 << 40;/' "$program"; }
plant_closed_window_ignored() { sed -i '/^            wanted.files.clear();/d; s/wanted.is_given_up = true;/wanted.is_given_up = wanted.files.is_empty();/' "$program"; }
plant_memory_not_asked() { sed -i 's/^const FOR_EACH_LINE: usize = 110;/const FOR_EACH_LINE: usize = 11;/' crates/app/src/memory.rs; }
plant_too_long_is_cut() { sed -i 's/^pub(crate) const MOST: usize = 2 << 30;/pub(crate) const MOST: usize = 3 << 30;/' crates/app/src/file.rs; }
plant_all_of_it_kept_each_time() { sed -i 's/let text = WithChanges { text: copy, since: TextCopy::changes_since };/let text = WithChanges { text: copy, since: |_: \&TextCopy, _: \&TextCopy| None };/' crates/app/src/file.rs; }
plant_told_from_anywhere() { sed -i 's/^is_usual=0$/is_usual=1/' tools/install; }
plant_entry_left_behind() { sed -i '/if ((is_usual)); then rm -f/d' tools/install; }
plant_line_given_too_early() { sed -i 's/Ok(Answer::Here) => {}/Ok(Answer::Here) => {}\n        Err(_) if line.is_some() => {}/' crates/instance/src/client.rs; }
plant_view_not_handed_on() { sed -i 's/^            Ok(Some(line)) => command::embedded(line),$/            Ok(Some(line)) if env::args_os().count() > 9 => command::embedded(line),\n            Ok(Some(line)) => program::embedded(line),/' "$main"; }
plant_file_goes_into_a_view() { sed -i 's/window = front.filter(|front| !program.is_in_host(\*front)).or(window);/window = front.or(window);/' "$program"; }
plant_asks_while_it_saves() { sed -i 's/file.is_unsaved() \&\& !file.is_being_saved()/file.is_unsaved()/' "$program"; }
plant_closes_what_is_not_in_the_save() { sed -i 's/self.saving != Saving::No \&\& self.writes == Some((self.text.version(), self.encoding))/self.saving != Saving::No/' crates/app/src/file.rs; }
plant_view_with_tabs() { sed -i 's/^        ui.set_visible(self.top, !is_bare)$/        ui.set_visible(self.top, true)/' crates/app/src/window.rs; }
plant_orphan_without_tabs() { sed -i 's/let is_bare = program.is_in_host(window);/let is_bare = true;/' "$program"; }
plant_given_up_too_early() { sed -i 's/window.filter(|window| program.is_in_host(\*window)) else {/window.filter(|_| false) else {/' "$program"; }
plant_host_not_answered() { sed -i 's/^            program.keep_open(window);$/            let _unanswered = program.is_in_host(window);/' "$program"; }
plant_host_not_asked() { sed -i 's/if !is_open {/if is_open {/' "$program"; }
plant_view_not_recovered() { sed -i 's/left.kept.path.as_ref().is_some_and(|own| is_same(own, path))/left.kept.path.is_none() \&\& is_same(path, path)/' "$program"; }
plant_first_command_forgotten() { sed -i 's/comes.recv_timeout(patience).is_err()/comes.recv_timeout(patience).is_ok()/' "$program"; }
