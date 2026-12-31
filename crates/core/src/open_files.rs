//! "Jo has this open". Stalwart has no lock that all programs see, and two
//! people who edit one file get a conflict copy. So DriveCraft leaves a marker
//! in the drive of the firm while a person has a file open:
//! `<drive>/.deskwork-open/<key of the path> <person>`.
//!
//! - The name says all, so one listing of the folder is enough.
//! - The content is a number that changes: Stalwart keeps the time of a file
//!   when a program writes the same content again (tested with 1.2.4).
//! - `Engine::hold_file` writes a marker, `Engine::renew_markers` renews it,
//!   and `Engine::release_file` removes it. A marker that nobody renews does
//!   not count: that computer sleeps, stopped, or has no connection.
//! - The time of a marker is the time of the server. The clock of a computer
//!   can be wrong, so the engine asks the server for the time (`CLOCK`).
//! - It is a warning, not a lock. Without an answer, the file opens.

use std::time::Duration;

use jiff::Timestamp;

/// The folder of the markers in a drive. It never syncs.
pub const FOLDER: &str = ".deskwork-open";
/// The start of the name of the file that gives the time of the server.
pub const CLOCK: &str = "clock";
/// DriveCraft writes its markers again after this time.
pub const RENEW: Duration = Duration::from_secs(60);
/// A marker counts for this time, in seconds: some renewals can fail.
const COUNTS: i64 = 5 * 60;
/// Nobody comes back for a marker of this age, in seconds.
const LEFT: i64 = 24 * 3600;

/// A file that another person has open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFile {
    /// `key` of its path.
    pub key: String,
    /// The name of the person before the "@".
    pub by: String,
}

/// The name of a path in the markers: FNV-1a, 64 bits, of the NFC form. It
/// must stay the same in each version of DriveCraft. The path begins with the
/// drive, so it is the same on each computer.
pub fn key(path: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let nfc: String = path.nfc().collect();
    let hash = nfc.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// The drive of a path, when other people can open its files: a drive has an
/// address as its name, and the drive of the user is only for the user.
pub fn shared_drive<'a>(provider: &str, path: &'a str, user: &str) -> Option<&'a str> {
    let (drive, rest) = path.split_once('/')?;
    let shared = drive.contains('@') && !drive.eq_ignore_ascii_case(user);
    (provider == "deskwork" && shared && !rest.is_empty()).then_some(drive)
}

/// True for the folder of the markers and all in it.
pub fn is_marker(provider: &str, path: &str) -> bool {
    provider == "deskwork" && crate::recycle::split_drive(path).1.split('/').next() == Some(FOLDER)
}

/// The filter rules that keep the markers out of the sync.
pub fn filter_rules(provider: &str) -> &'static [&'static str] {
    match provider {
        "deskwork" => &["- /*@*/.deskwork-open/**", "- /.deskwork-open/**"],
        _ => &[],
    }
}

/// The name of the marker of `who` (`recycle::who`) for a file.
pub fn marker(path: &str, who: &str) -> String {
    format!("{} {who}", key(path))
}

fn parse(name: &str) -> Option<OpenFile> {
    let (key, by) = name.split_once(' ')?;
    let is_key = key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit());
    (is_key && !by.is_empty()).then(|| OpenFile {
        key: key.to_string(),
        by: by.to_string(),
    })
}

/// The markers of other people than `me`: the names and the times of a
/// listing.
pub fn of_others(listing: &[(String, Timestamp)], me: &str) -> Vec<(String, Timestamp)> {
    let others = listing
        .iter()
        .filter(|(name, _)| parse(name).is_some_and(|m| m.by != me));
    others.cloned().collect()
}

/// The files that people have open at `now`, the time of the server.
pub fn counting(markers: &[(String, Timestamp)], now: Timestamp) -> Vec<OpenFile> {
    let live = markers
        .iter()
        .filter(|(_, time)| now.as_second() - time.as_second() <= COUNTS);
    let mut open: Vec<OpenFile> = live.filter_map(|(name, _)| parse(name)).collect();
    open.sort_by(|a, b| (&a.key, &a.by).cmp(&(&b.key, &b.by)));
    open
}

/// The names of the markers that nobody removed.
pub fn left(markers: &[(String, Timestamp)], now: Timestamp) -> Vec<String> {
    let old = markers
        .iter()
        .filter(|(_, time)| now.as_second() - time.as_second() > LEFT);
    old.map(|(name, _)| name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASE: &str = "documents@x.test/Matters/M-1042 X/Lease é.docx";

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    /// Two versions of DriveCraft must find the markers of each other.
    #[test]
    fn a_key_never_changes() {
        assert_eq!(key(""), "cbf29ce484222325");
        assert_eq!(key("a"), "af63dc4c8601ec8c");
        let nfd = LEASE.replace('é', "e\u{301}");
        assert_eq!(key(LEASE), key(&nfd));
        assert_ne!(key(LEASE), key(&LEASE.replace("1042", "1043")));
    }

    #[test]
    fn only_a_drive_of_more_people_has_markers() {
        let shared = |path| shared_drive("deskwork", path, "Sam@x.test");
        assert_eq!(shared(LEASE), Some("documents@x.test"));
        assert_eq!(shared("sam@x.test/note.docx"), None);
        assert_eq!(shared("documents@x.test"), None);
        assert_eq!(shared("note.docx"), None);
        assert_eq!(shared_drive("nextcloud", LEASE, ""), None);
    }

    #[test]
    fn the_folder_of_the_markers_is_no_document() {
        assert!(is_marker("deskwork", "documents@x.test/.deskwork-open"));
        assert!(is_marker("deskwork", "documents@x.test/.deskwork-open/a b"));
        assert!(!is_marker("deskwork", "documents@x.test/Matters"));
        assert!(!is_marker("sftp", ".deskwork-open/a"));
    }

    #[test]
    fn a_marker_counts_while_a_person_renews_it() {
        let marker = |who, time| (marker(LEASE, who), at(time));
        let listing = [
            marker("me", 0),
            marker("jo", -290),
            marker("kim", -310),
            // The clock of the server moved a little since the question.
            marker("lee", 5),
            marker("max", -100_000),
            ("clock jo".into(), at(0)),
            ("notes.txt".into(), at(0)),
        ];
        let others = of_others(&listing, "me");
        let open = counting(&others, at(0));
        let who: Vec<_> = open.iter().map(|o| o.by.as_str()).collect();
        assert_eq!(who, ["jo", "lee"]);
        assert!(open.iter().all(|o| o.key == key(LEASE)));
        assert_eq!(left(&others, at(0)), [super::marker(LEASE, "max")]);
    }
}
