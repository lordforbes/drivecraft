//! The recycle bin of Deskwork. Stalwart deletes a file for ever, and a file
//! of the firm is a file of all its people. So DriveCraft moves a file that
//! the user deletes to `<drive>/Recycle bin/<time> <user>/<path>`:
//!
//! - Each drive has its own bin, so a private file never goes to the bin of
//!   the firm, and the people who could open a file can get it back.
//! - The folder has the time (UTC) and the user, so two deletes of one name
//!   do not meet, and a person sees who deleted a file.
//! - The bin never syncs and gets no placeholders (`in_bin`).
//!
//! `Engine::recycle` moves, `Engine::recycle_deletes` does it before bisync
//! deletes, and `Engine::restore_deleted` moves back.

use jiff::Timestamp;

/// The name of the bin in each drive.
pub const BIN: &str = "Recycle bin";

/// A file in a bin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    /// Its path in the account now.
    pub in_bin: String,
    /// The path that it had.
    pub path: String,
    pub deleted: Timestamp,
    /// The user who deleted it: the name before the "@".
    pub by: String,
    pub size: u64,
}

/// True for a provider without a trash of its own, where DriveCraft makes a
/// bin.
pub fn recycles(provider: &str) -> bool {
    provider == "deskwork"
}

/// The first part of a path and the rest, when the first part is a drive
/// (`sam@firm.example`). Else no drive: the bin is in the root.
fn drive(path: &str) -> (Option<&str>, &str) {
    match path.split_once('/') {
        Some((drive, rest)) if drive.contains('@') => (Some(drive), rest),
        None if path.contains('@') => (Some(path), ""),
        _ => (None, path),
    }
}

/// True for a bin and for each path in it.
pub fn in_bin(provider: &str, path: &str) -> bool {
    recycles(provider) && drive(path).1.split('/').next() == Some(BIN)
}

/// The filter rules that keep the bins out of the sync.
pub fn filter_rules(provider: &str) -> &'static [&'static str] {
    match recycles(provider) {
        true => &["- /*@*/Recycle bin/**", "- /Recycle bin/**"],
        false => &[],
    }
}

/// The name of a person in a file name: the part of the address before the
/// "@".
pub fn who(user: &str) -> String {
    let who: String = user
        .split('@')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if who.is_empty() { "user".into() } else { who }
}

/// The name of the folder for the files that `user` deletes now.
pub fn stamp(now: Timestamp, user: &str) -> String {
    format!("{} {}", now.strftime("%Y-%m-%d %H%M%S"), who(user))
}

/// The path in the bin for a file or folder that is deleted. None for a path
/// that has no place in a bin: a drive, or a path in a bin.
pub fn path_in_bin(path: &str, stamp: &str) -> Option<String> {
    let (drive, rest) = drive(path);
    if rest.is_empty() || rest.split('/').next() == Some(BIN) {
        return None;
    }
    let bin = format!("{BIN}/{stamp}/{rest}");
    Some(match drive {
        Some(drive) => format!("{drive}/{bin}"),
        None => bin,
    })
}

/// The start of a path up to its drive ("" for the root, with a slash at the
/// end for a drive), and the path from there.
pub fn split_drive(path: &str) -> (&str, &str) {
    path.split_at(path.len() - drive(path).1.len())
}

/// The folder of one delete in a bin (`stamp`), of a file in it.
pub fn stamp_folder(in_bin: &str) -> Option<String> {
    let (drive, rest) = split_drive(in_bin);
    let mut parts = rest.split('/');
    let (bin, stamp) = (parts.next().filter(|p| *p == BIN)?, parts.next()?);
    Some(format!("{drive}{bin}/{stamp}"))
}

/// What the path of a file in a bin says. None for a file that DriveCraft
/// did not put there.
pub fn parse(in_bin: &str, size: u64) -> Option<Deleted> {
    let (drive, rest) = drive(in_bin);
    let rest = rest.strip_prefix(BIN)?.strip_prefix('/')?;
    let (stamp, rest) = rest.split_once('/')?;
    let (time, by) = (stamp.get(..17)?, stamp.get(17..)?.strip_prefix(' ')?);
    let time = jiff::civil::DateTime::strptime("%Y-%m-%d %H%M%S", time).ok()?;
    let deleted = jiff::tz::TimeZone::UTC.to_timestamp(time).ok()?;
    (!rest.is_empty() && !by.is_empty()).then(|| Deleted {
        in_bin: in_bin.to_string(),
        path: match drive {
            Some(drive) => format!("{drive}/{rest}"),
            None => rest.to_string(),
        },
        deleted,
        by: by.to_string(),
        size,
    })
}

/// Another name for a restored file whose first name is not free: `n` counts
/// from 1.
pub fn restored_name(path: &str, n: usize) -> String {
    let at = path.rfind('/').map_or(0, |i| i + 1);
    let (folder, name) = path.split_at(at);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    match n {
        1 => format!("{folder}{stem} (restored){ext}"),
        n => format!("{folder}{stem} (restored {n}){ext}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: &str = "2026-12-31 130422 sam";

    #[test]
    fn each_drive_has_its_own_bin() {
        let firm = "documents@firm.test/Matters/M-1 A/w.docx";
        let bin = "documents@firm.test/Recycle bin/2026-12-31 130422 sam/Matters/M-1 A/w.docx";
        assert_eq!(path_in_bin(firm, STAMP).as_deref(), Some(bin));
        assert_eq!(
            path_in_bin("Docs/a.txt", STAMP).as_deref(),
            Some("Recycle bin/2026-12-31 130422 sam/Docs/a.txt")
        );
        for path in [firm, "Docs/a.txt", "sam@firm.test/x"] {
            let bin = path_in_bin(path, STAMP).unwrap();
            let back = parse(&bin, 7).unwrap();
            assert_eq!((back.path.as_str(), back.by.as_str()), (path, "sam"));
            assert_eq!(back.deleted.to_string(), "2026-12-31T13:04:22Z");
            assert!(in_bin("deskwork", &bin));
            assert!(!in_bin("deskwork", path) && !in_bin("onedrive", &bin));
        }
    }

    #[test]
    fn a_drive_and_a_bin_do_not_go_to_a_bin() {
        for path in [
            "sam@firm.test",
            "sam@firm.test/Recycle bin",
            "Recycle bin/x",
        ] {
            assert_eq!(path_in_bin(path, STAMP), None, "{path}");
        }
        // A folder of a person with that name, deeper.
        let deeper = "sam@firm.test/Notes/Recycle bin/x";
        assert!(!in_bin("deskwork", deeper) && path_in_bin(deeper, STAMP).is_some());
    }

    #[test]
    fn other_files_in_a_bin_are_not_ours() {
        for path in [
            "a@b/Recycle bin/x.txt",
            "a@b/Recycle bin/2026-12-31 130422 sam",
            "a@b/Recycle bin/2026-99-31 130422 sam/x",
            "a@b/Recycle bin/2026-12-31 130422/x",
            "a@b/Recycle bin/été été été été été/x",
            "a@b/Other/2026-12-31 130422 sam/x",
        ] {
            assert_eq!(parse(path, 0), None, "{path}");
        }
    }

    #[test]
    fn a_stamp_has_the_time_and_a_safe_name() {
        let now: Timestamp = "2026-12-31T13:04:22Z".parse().unwrap();
        assert_eq!(stamp(now, "sam@firm.test"), STAMP);
        assert_eq!(stamp(now, "a/../b@x"), "2026-12-31 130422 a..b");
        assert_eq!(stamp(now, ""), "2026-12-31 130422 user");
    }

    #[test]
    fn a_restored_file_keeps_its_ending() {
        assert_eq!(restored_name("d/a.docx", 1), "d/a (restored).docx");
        assert_eq!(restored_name("d.x/a", 2), "d.x/a (restored 2)");
        assert_eq!(restored_name(".env", 1), ".env (restored)");
    }
}
