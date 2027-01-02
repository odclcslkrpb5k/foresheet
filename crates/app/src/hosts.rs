//! Whether programs that show others in their windows find this one: what `tools/install` asks, once it has written our entry.

use std::ffi::OsStr;
use std::path::Path;

use paranoid_ui::{AllInstalled, Refused};

use crate::Failure;

/// The name of our entry, which is that of the desktop file too.
const ID: &str = "foresheet";

/// Looks as they do, and says why if they do not find it.
///
/// # Errors
/// When our entry is not there, or does not count.
pub(crate) fn find_us() -> Result<(), Failure> {
    let all = AllInstalled::read();
    if all.applications.iter().any(|found| found.id == ID) {
        return Ok(());
    }
    Err(why(&all.refused).into())
}

fn why(refused: &[(std::path::PathBuf, Refused)]) -> String {
    // A whole folder may be refused, and ours with it.
    let is_ours =
        |path: &Path| path.file_stem() == Some(OsStr::new(ID)) || path.ends_with("embedded");
    let ours = refused.iter().find(|(path, _)| is_ours(path));
    ours.map_or_else(
        || "there is no entry for other programs, or its program is gone".to_owned(),
        |(path, why)| format!("{}: {why}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_wrong_with_ours_and_not_with_others() {
        let folder = Path::new("/home/me/.local/share/paranoid/embedded");
        let other = (folder.join("org.example.Viewer.embedded"), Refused::NoProgram);
        let ours = (folder.join("foresheet.embedded"), Refused::Writable("/home/me/.local".into()));
        assert!(why(&[other.clone(), ours]).contains("\"chmod go-w\""));
        assert!(why(&[(folder.into(), Refused::Unreadable)]).contains("cannot be read"));
        assert!(why(&[other]).contains("no entry"));
    }
}
