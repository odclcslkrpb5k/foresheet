//! Files that were dropped on a window, as `text/uri-list` names them (RFC 2483). Any program can send that, so nothing about it is believed.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

use paranoid_ui::Got;

/// The format that file managers offer.
pub(crate) const FORMAT: &str = "text/uri-list";

/// So many files are opened by one drop. More are a mistake: a folder's whole contents, say.
const MOST: usize = 50;

/// The files that are named, and a line for each that cannot be opened.
pub(crate) fn read(got: &Got) -> (Vec<PathBuf>, Vec<String>) {
    let (mut paths, mut failed) = (Vec::new(), Vec::new());
    let Got::Data { format, bytes } = got else { return (paths, failed) };
    if format != FORMAT {
        return (paths, failed);
    }
    let lines = bytes.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii);
    let mut lines = lines.filter(|line| !line.is_empty() && !line.starts_with(b"#"));
    for line in lines.by_ref().take(MOST) {
        match path(line) {
            Some(path) => paths.push(path),
            None => failed.push(format!(
                "{}: this is no file on this computer",
                String::from_utf8_lossy(line).escape_debug()
            )),
        }
    }
    let rest = lines.count();
    if rest > 0 {
        failed.push(format!("{rest} more: only {MOST} are opened at once"));
    }
    (paths, failed)
}

/// `file:///a%20b` or `file://localhost/a%20b`, and nothing that is elsewhere.
fn path(uri: &[u8]) -> Option<PathBuf> {
    let rest = uri.strip_prefix(b"file://")?;
    let mut rest = rest.strip_prefix(b"localhost").unwrap_or(rest).iter().copied();
    let mut bytes = Vec::with_capacity(rest.len());
    while let Some(byte) = rest.next() {
        bytes.push(if byte == b'%' {
            let mut digit = || char::from(rest.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            u8::try_from(high.saturating_mul(16).saturating_add(low)).ok()?
        } else {
            byte
        });
    }
    // No file has a zero in its name.
    let path = Some(bytes).filter(|bytes| !bytes.contains(&0)).map(OsString::from_vec);
    path.map(PathBuf::from).filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn dropped(text: &[u8]) -> (Vec<PathBuf>, Vec<String>) {
        read(&Got::Data { format: FORMAT.into(), bytes: text.into() })
    }

    #[test]
    fn files_are_read_and_all_else_is_told() {
        let (paths, failed) = dropped(
            b"# from somewhere\r\nfile:///a\r\nfile://localhost/b%20c%C3%A9\r\n\r\nfile:///%ff",
        );
        let odd = PathBuf::from(OsString::from_vec(b"/\xff".into()));
        assert_eq!(paths, [PathBuf::from("/a"), PathBuf::from("/b c\u{e9}"), odd]);
        assert!(failed.is_empty(), "{failed:?}");
        let bad = [
            "sftp://host/a",
            "file://host/a",
            "file:///a%0",
            "file:///a%zz",
            "file:///a%00b",
            "/a",
            "file:",
        ];
        for bad in bad {
            let (paths, failed) = dropped(bad.as_bytes());
            assert_eq!((paths.len(), failed.len()), (0, 1), "{bad}");
        }
        let many = "file:///a\n".repeat(MOST + 7);
        let (paths, failed) = dropped(many.as_bytes());
        assert_eq!((paths.len(), failed.len()), (MOST, 1));
        assert!(failed[0].starts_with("7 more"));
        assert_eq!(read(&Got::Nothing), (Vec::new(), Vec::new()));
    }

    proptest! {
        #[test]
        fn whatever_comes_is_read(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let (paths, _) = dropped(&bytes);
            prop_assert!(paths.iter().all(|path| path.is_absolute()));
        }
    }
}
