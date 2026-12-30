//! `agree REPOSITORY...` compares our changes with git's, for each file that each commit there changed, and says in how many the marked
//! lines are the same (docs/plan.md, goal 4). It runs git in them: name only repositories that you trust.

use std::collections::BTreeSet;
use std::error::Error;
use std::ffi::OsStr;
use std::io::Write as _;
use std::ops::Range;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, io};

use foresheet_changes::{Change, changes};

type Failure = Box<dyn Error>;

fn git<S: AsRef<OsStr>>(repository: &Path, words: &[S]) -> Result<Vec<u8>, Failure> {
    let output = Command::new("git").arg("-C").arg(repository).args(words).output()?;
    // 1 is git's for "there are differences".
    if output.status.code().is_none_or(|code| code > 1) {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    Ok(output.stdout)
}

/// The lines of `-1,2` or `+3`, from 0. Where there are none, git names the line before.
fn side(word: &str) -> Option<Range<usize>> {
    let (start, count) = word.get(1..)?.split_once(',').unwrap_or((word.get(1..)?, "1"));
    let (start, count): (usize, usize) = (start.parse().ok()?, count.parse().ok()?);
    let start = if count == 0 { start } else { start.checked_sub(1)? };
    Some(start..start.checked_add(count)?)
}

fn gits(folder: &Path) -> Result<Vec<Change>, Failure> {
    let words = "diff --no-index --no-ext-diff --no-textconv --no-color --text --unified=0 --inter-hunk-context=0 \
                 --indent-heuristic --diff-algorithm=histogram old new";
    let printed = git(folder, &words.split(' ').collect::<Vec<_>>())?;
    let printed = String::from_utf8_lossy(&printed);
    let heads = printed.lines().filter_map(|line| line.strip_prefix("@@ "));
    let change = |head: &str| {
        let mut words = head.split(' ');
        Some(Change { old: side(words.next()?)?, new: side(words.next()?)? })
    };
    heads.map(|head| change(head).ok_or_else(|| head.into())).collect()
}

fn marked(changes: &[Change]) -> usize {
    changes.iter().map(|change| change.old.len().saturating_add(change.new.len())).sum()
}

fn main() -> Result<(), Failure> {
    let folder = env::temp_dir().join(format!("foresheet-agree-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let done = compare(&folder);
    fs::remove_dir_all(&folder)?;
    done
}

fn compare(folder: &Path) -> Result<(), Failure> {
    let mut out = io::stdout().lock();
    let (mut times, mut seen) = (Vec::<Duration>::new(), BTreeSet::new());
    let (mut others, mut more) = (0_usize, 0_usize);
    for repository in env::args_os().skip(1) {
        let repository = Path::new(&repository);
        let words = [
            "log",
            "--first-parent",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--format=",
            "--diff-filter=M",
        ];
        let log = String::from_utf8_lossy(&git(repository, &words)?).into_owned();
        for line in log.lines() {
            // `:100644 100644 OLD NEW M<tab>PATH`, and only plain files.
            let (about, path) = line.split_once('\t').ok_or("git's log is not as expected")?;
            let words: Vec<&str> = about.split(' ').collect();
            let [":100644" | ":100755", _, old, new, _] = words[..] else { continue };
            if !seen.insert((old.to_owned(), new.to_owned())) {
                continue;
            }
            let text = |id: &str| -> Result<_, Failure> {
                Ok(String::from_utf8(git(repository, &["cat-file", "blob", id])?).ok())
            };
            let (Some(old), Some(new)) = (text(old)?, text(new)?) else { continue };
            if old.contains('\0') || new.contains('\0') {
                continue;
            }
            fs::write(folder.join("old"), &old)?;
            fs::write(folder.join("new"), &new)?;
            let start = Instant::now();
            let ours = changes(&old, &new, &mut || true).map_err(|why| format!("{why:?}"))?;
            times.push(start.elapsed());
            let gits = gits(folder)?;
            if ours != gits {
                others = others.saturating_add(1);
                more = more.saturating_add((marked(&ours) > marked(&gits)).into());
                writeln!(
                    out,
                    "{}: {path}\n  ours {ours:?}\n  git's {gits:?}",
                    repository.display()
                )?;
            }
        }
    }
    times.sort_unstable();
    let count = times.len();
    let at =
        |percent: usize| times.get(count.saturating_mul(percent).div_ceil(100).saturating_sub(1));
    let same = count.saturating_sub(others).saturating_mul(10_000).checked_div(count).unwrap_or(0);
    let (whole, part) = (same.div_euclid(100), same.rem_euclid(100));
    writeln!(
        out,
        "{count} files, the same lines in {whole}.{part:02}%; more lines than git in {more}"
    )?;
    writeln!(out, "median {:?}, p99 {:?}, most {:?}", at(50), at(99), at(100))?;
    Ok(())
}
