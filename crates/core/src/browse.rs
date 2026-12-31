//! What the Files view shows: the matters, the files in a folder, the files
//! that changed last, and the names that match some words.
//!
//! This module only reads: the folders on the disk, the lists of the last
//! sync, and the list of the files that are only online. It calls no rclone,
//! so the view works without a connection and never waits for a sync. The two
//! changes that the view makes itself, a new name (`rename`) and a new
//! document (`new_document`), are changes on this computer. They never replace
//! a file, and the next sync sends them.

use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::listings::fold;
use crate::ondemand::{self, Local, OnDemand, SUFFIX, Stamp};
use crate::reconcile::SizeTime;
use crate::settings::{Account, Settings, nfc};

/// The folder of the matters in a drive. The Deskwork hub makes it.
pub const MATTERS: &str = "Matters";
/// The folder of the shared documents beside it.
pub const TEAM: &str = "Team";

/// Where the files are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On this computer and online.
    Here,
    /// On this computer, with a change that the next sync sends.
    ToSend,
    /// Only online.
    Online,
    /// A folder with files of both kinds.
    Some,
    /// A folder without files that DriveCraft knows.
    Empty,
}

/// A file or folder in the view.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// The path in the account, without the ending of a placeholder.
    pub path: String,
    pub folder: bool,
    pub size: Option<u64>,
    /// For a folder, the last change of a file in it.
    pub modified: Option<jiff::Timestamp>,
    pub place: Place,
    /// A placeholder on this computer: a file that is only online, or a
    /// folder that is not open yet.
    pub placeholder: bool,
}

impl Item {
    /// The entry on the disk.
    pub fn on_disk(&self, a: &Account) -> PathBuf {
        on_disk(&a.local_dir, &self.path, self.placeholder)
    }
}

fn on_disk(local_dir: &Path, path: &str, placeholder: bool) -> PathBuf {
    match placeholder {
        true => ondemand::disk_path(local_dir, &format!("{path}{SUFFIX}")),
        false => ondemand::disk_path(local_dir, path),
    }
}

/// The folder of one matter.
#[derive(Clone, Debug, PartialEq)]
pub struct Matter {
    /// For example "M-1042". Empty for a folder without a number.
    pub number: String,
    pub title: String,
    pub item: Item,
}

/// The drives of a Deskwork account on this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drives {
    /// The drive with the matters, by its name (an email address).
    pub firm: Option<String>,
    /// The other drives: the own drive of the person.
    pub own: Vec<String>,
    /// The folder of the matters is not open yet (`Item::placeholder`).
    pub matters_closed: bool,
}

/// The files that DriveCraft knows, also in folders that are not on this
/// computer. A folder that the user did not open has no known files.
pub struct Known {
    here: HashMap<String, SizeTime>,
    online: HashMap<String, Option<SizeTime>>,
    closed: HashSet<String>,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    here: usize,
    online: usize,
    modified: Option<jiff::Timestamp>,
}

impl Sum {
    fn place(&self) -> Place {
        match (self.here, self.online) {
            (0, 0) => Place::Empty,
            (_, 0) => Place::Here,
            (0, _) => Place::Online,
            _ => Place::Some,
        }
    }
}

impl Known {
    pub fn load(a: &Account) -> Known {
        let session = crate::listings::session_name(&a.local_dir, &a.remote_fs());
        let [here, _] = crate::listings::prior(&Settings::bisync_dir(), &session);
        let state = OnDemand::load(&OnDemand::file(&a.id)).unwrap_or_default();
        Known::new(crate::listings::entries(&here), &state)
    }

    fn new(mut here: HashMap<String, SizeTime>, state: &OnDemand) -> Known {
        let version = |path: &String| {
            let (size, time) = state.online_versions.get(path)?;
            Some((*size, time.parse().ok()?))
        };
        let online: HashMap<_, _> = state
            .online_files
            .iter()
            .map(|p| (nfc(p), version(p)))
            .collect();
        here.retain(|p, _| !online.contains_key(p));
        Known {
            here,
            online,
            closed: state.closed_folders.iter().map(|p| nfc(p)).collect(),
        }
    }

    /// The files under each entry of `folder`, by the name of the entry.
    fn sums(&self, folder: &str) -> HashMap<String, Sum> {
        let folder = nfc(folder);
        let child = |path: &str| -> Option<String> {
            let rest = match folder.as_str() {
                "" => path,
                folder => path.strip_prefix(folder)?.strip_prefix('/')?,
            };
            Some(rest.split('/').next()?.to_string())
        };
        let mut sums: HashMap<String, Sum> = HashMap::new();
        for (path, (_, time)) in &self.here {
            if let Some(name) = child(path) {
                let sum = sums.entry(name).or_default();
                sum.here += 1;
                sum.modified = sum.modified.max(Some(*time));
            }
        }
        for (path, version) in &self.online {
            if let Some(name) = child(path) {
                let sum = sums.entry(name).or_default();
                sum.online += 1;
                sum.modified = sum.modified.max(version.map(|(_, time)| time));
            }
        }
        for path in &self.closed {
            if let Some(name) = child(path) {
                sums.entry(name).or_default().online += 1;
            }
        }
        sums
    }

    /// The files and folders in `folder`, folders first, by name.
    pub fn list(&self, a: &Account, folder: &str) -> Result<Vec<Item>> {
        let dir = match folder {
            "" => a.local_dir.clone(),
            folder => ondemand::disk_path(&a.local_dir, folder),
        };
        let sums = self.sums(folder);
        let mut items = Vec::new();
        for entry in std::fs::read_dir(dir)?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let (name, usable) = ondemand::synced_name(&entry.file_name());
            // Hidden files, system files, and downloads that run.
            if !usable || name.starts_with('.') || crate::snapshot::is_junk(&name) {
                continue;
            }
            let placeholder = meta.is_file() && meta.len() == 0 && name.ends_with(SUFFIX);
            let name = match placeholder {
                true => name.trim_end_matches(SUFFIX).to_string(),
                false => name,
            };
            let path = match folder {
                "" => name.clone(),
                folder => format!("{folder}/{name}"),
            };
            if crate::recycle::in_bin(&a.provider, &path) {
                continue;
            }
            let key = nfc(&path);
            let closed = placeholder && self.closed.contains(&key);
            let sum = sums.get(&nfc(&name)).copied().unwrap_or_default();
            let item = if closed || meta.is_dir() {
                Item {
                    folder: true,
                    size: None,
                    modified: sum.modified,
                    place: if closed { Place::Online } else { sum.place() },
                    placeholder,
                    name,
                    path,
                }
            } else if placeholder {
                let version = self.online.get(&key).copied().flatten();
                Item {
                    folder: false,
                    size: version.map(|v| v.0),
                    modified: version.map(|v| v.1),
                    place: Place::Online,
                    placeholder,
                    name,
                    path,
                }
            } else if meta.is_file() {
                let now = Stamp {
                    len: meta.len(),
                    modified: meta.modified().ok(),
                }
                .version();
                let last = self.here.get(&key);
                let same = now
                    .zip(last)
                    .is_some_and(|(now, last)| !crate::reconcile::changed_here(now, *last));
                Item {
                    folder: false,
                    size: Some(meta.len()),
                    modified: now.map(|v| v.1),
                    place: if same { Place::Here } else { Place::ToSend },
                    placeholder,
                    name,
                    path,
                }
            } else {
                continue; // A link: DriveCraft does not sync it.
            };
            items.push(item);
        }
        items.sort_by_key(|i| (!i.folder, i.name.to_lowercase()));
        Ok(items)
    }

    /// The matters in the drive of the firm, the last changed first.
    pub fn matters(&self, a: &Account, firm: &str) -> Vec<Matter> {
        let items = self.list(a, &format!("{firm}/{MATTERS}"));
        let folders = items.unwrap_or_default().into_iter().filter(|i| i.folder);
        let mut matters: Vec<Matter> = folders
            .map(|item| {
                let (number, title) = matter_name(&item.name);
                Matter {
                    number: number.into(),
                    title: title.into(),
                    item,
                }
            })
            .collect();
        matters.sort_by(|a, b| {
            let key = |m: &Matter| (m.item.modified, m.number.clone());
            key(b).cmp(&key(a))
        });
        matters
    }

    /// The files that changed last, the newest first.
    pub fn recent(&self, a: &Account, limit: usize) -> Vec<Item> {
        self.newest(a, limit, |_| true)
    }

    /// The files under `folder` whose names have all `words`, the newest
    /// first. A folder that the user did not open has no known files.
    pub fn find(&self, a: &Account, folder: &str, words: &str, limit: usize) -> Vec<Item> {
        let words: Vec<String> = words.split_whitespace().map(fold).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let folder = nfc(folder);
        self.newest(a, limit, |path| {
            let name = fold(path.rsplit('/').next().unwrap_or(path));
            (folder.is_empty() || crate::settings::is_strictly_under(path, &folder))
                && words.iter().all(|w| name.contains(w))
        })
    }

    fn newest(&self, a: &Account, limit: usize, wanted: impl Fn(&str) -> bool) -> Vec<Item> {
        let here = self.here.iter().map(|(p, v)| (p, Some(*v), false));
        let online = self.online.iter().map(|(p, v)| (p, *v, true));
        let mut files: Vec<_> = here.chain(online).filter(|(p, ..)| wanted(p)).collect();
        files.sort_by(|(a, x, _), (b, y, _)| {
            let time = |v: &Option<SizeTime>| v.map(|v| v.1);
            time(y).cmp(&time(x)).then(a.cmp(b))
        });
        files
            .into_iter()
            .filter_map(|(path, version, online)| {
                // The user can have deleted or renamed it after the sync.
                let there = match online {
                    true => {
                        ondemand::local_kind(&a.local_dir, &format!("{path}{SUFFIX}"))
                            == Local::Placeholder
                    }
                    false => ondemand::local_kind(&a.local_dir, path) == Local::File,
                };
                there.then(|| Item {
                    name: path.rsplit('/').next().unwrap_or(path).to_string(),
                    path: path.clone(),
                    folder: false,
                    size: version.map(|v| v.0),
                    modified: version.map(|v| v.1),
                    place: if online { Place::Online } else { Place::Here },
                    placeholder: online,
                })
            })
            .take(limit)
            .collect()
    }
}

/// The number and the title in the name of a matter folder:
/// "M-1042 Test Harper - will". The same rule as the hub.
pub fn matter_name(name: &str) -> (&str, &str) {
    let (number, title) = name.split_once(' ').unwrap_or((name, ""));
    let digits = number.strip_prefix("M-").unwrap_or_default();
    if (3..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
        (number, title)
    } else {
        ("", name)
    }
}

/// The drives of a Deskwork account that are on this computer.
pub fn drives(a: &Account) -> Drives {
    let mut found = Drives::default();
    let Ok(entries) = std::fs::read_dir(&a.local_dir) else {
        return found;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| ondemand::synced_name(&e.file_name()).0)
        .filter(|name| name.contains('@'))
        .collect();
    names.sort();
    // Some(true) for an open folder, Some(false) for one that is not open yet.
    let folder = |drive: &str, name: &str| {
        let path = format!("{drive}/{name}");
        if ondemand::local_kind(&a.local_dir, &path) == Local::Folder {
            return Some(true);
        }
        let closed = ondemand::local_kind(&a.local_dir, &format!("{path}{SUFFIX}"));
        (closed == Local::Placeholder).then_some(false)
    };
    // The hub makes both folders in the drive of the firm. A person can have
    // a folder "Matters" too.
    let firm = names
        .iter()
        .filter(|n| folder(n, MATTERS).is_some())
        .max_by_key(|n| (folder(n, TEAM).is_some(), std::cmp::Reverse(*n)))
        .cloned();
    found.matters_closed = firm
        .as_ref()
        .is_some_and(|f| folder(f, MATTERS) == Some(false));
    found.own = names;
    found.own.retain(|n| Some(n) != firm.as_ref());
    found.firm = firm;
    found
}

/// Why a name is not possible, for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadName {
    Empty,
    /// A character that Windows does not accept: the file goes to all
    /// computers of the firm.
    Character,
    /// A name that never syncs, or that ends with a point.
    Refused,
}

/// Checks a new name that the user typed. Returns it without spaces around.
pub fn check_name(name: &str) -> std::result::Result<String, BadName> {
    let name = nfc(name.trim());
    let device = name.split('.').next().unwrap_or_default().to_uppercase();
    let number = |s: &str| s.len() == 1 && matches!(s.as_bytes()[0], b'1'..=b'9');
    if name.is_empty() {
        Err(BadName::Empty)
    } else if name
        .chars()
        .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        Err(BadName::Character)
    } else if name.starts_with('.')
        || name.ends_with('.')
        || name.ends_with(SUFFIX)
        || name.eq_ignore_ascii_case(crate::recycle::BIN)
        || crate::snapshot::is_junk(&name)
        || matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || device.strip_prefix("COM").is_some_and(number)
        || device.strip_prefix("LPT").is_some_and(number)
    {
        Err(BadName::Refused)
    } else {
        Ok(name)
    }
}

/// The name with the ending of `old`: the user types "Lease", and the file
/// stays a ".docx".
pub fn with_ending(name: &str, old: &str) -> String {
    let ending = match old.rfind('.') {
        Some(i) if i > 0 => &old[i..],
        _ => return name.to_string(),
    };
    match name.to_lowercase().ends_with(&ending.to_lowercase()) {
        true => name.to_string(),
        false => format!("{name}{ending}"),
    }
}

/// True when a file, a folder, or a placeholder has this name in `folder`, in
/// any letter case.
fn is_taken(local_dir: &Path, folder: &str, name: &str) -> bool {
    let path = match folder {
        "" => name.to_string(),
        folder => format!("{folder}/{name}"),
    };
    ondemand::name_here(local_dir, &path).is_some()
        || ondemand::name_here(local_dir, &format!("{path}{SUFFIX}")).is_some()
}

/// Gives a file or folder another name, in the same folder. The next sync
/// does it online too, also for a placeholder. Never replaces a file. Returns
/// the new path.
pub fn rename(a: &Account, item: &Item, name: &str) -> Result<String> {
    let folder = ondemand::parent(&item.path);
    if fold(name) != fold(&item.name) && is_taken(&a.local_dir, folder, name) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let to = match folder {
        "" => name.to_string(),
        folder => format!("{folder}/{name}"),
    };
    let ending = if item.placeholder { SUFFIX } else { "" };
    ondemand::rename_here(
        &a.local_dir,
        &format!("{}{ending}", item.path),
        &format!("{to}{ending}"),
    )?;
    Ok(to)
}

/// What "New" makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewKind {
    Document,
    Spreadsheet,
    Folder,
}

impl NewKind {
    pub fn ending(self) -> &'static str {
        match self {
            NewKind::Document => ".docx",
            NewKind::Spreadsheet => ".xlsx",
            NewKind::Folder => "",
        }
    }

    fn content(self) -> &'static [u8] {
        match self {
            NewKind::Document => include_bytes!("../assets/empty.docx"),
            NewKind::Spreadsheet => include_bytes!("../assets/empty.xlsx"),
            NewKind::Folder => &[],
        }
    }
}

/// Makes an empty document, spreadsheet, or folder in `folder`. Never
/// replaces a file. Returns its path.
pub fn new_document(a: &Account, folder: &str, name: &str, kind: NewKind) -> Result<String> {
    let name = match kind {
        NewKind::Folder => name.to_string(),
        _ => with_ending(name, &format!("x{}", kind.ending())),
    };
    if is_taken(&a.local_dir, folder, &name) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let path = match folder {
        "" => name.clone(),
        folder => format!("{folder}/{name}"),
    };
    if folder.split('/').any(|part| part == "..") {
        return Err(Error::from(ErrorKind::InvalidInput));
    }
    let dir = match folder {
        "" => a.local_dir.clone(),
        folder => ondemand::disk_path(&a.local_dir, folder),
    };
    let to = dir.join(&name);
    if kind == NewKind::Folder {
        std::fs::create_dir(to)?;
    } else {
        std::fs::File::create_new(to)?.write_all(kind.content())?;
    }
    Ok(path)
}

/// The folder of the copies that people only read, outside the synced
/// folders.
fn copies() -> PathBuf {
    crate::Settings::data_dir().join("copies to read")
}

/// Makes a copy of a file that a person can only read, because a colleague has
/// the file open. `name` is the name of the copy. The next start of DriveCraft
/// deletes it (`remove_copies`).
pub fn copy_to_read(file: &Path, name: &str) -> Result<PathBuf> {
    copy_to_read_in(&copies(), file, name)
}

fn copy_to_read_in(copies: &Path, file: &Path, name: &str) -> Result<PathBuf> {
    // The last version, also when an old copy is still open.
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let folder = copies.join(now.as_nanos().to_string());
    std::fs::create_dir_all(&folder)?;
    let copy = folder.join(name);
    std::fs::copy(file, &copy)?;
    let mut rights = std::fs::metadata(&copy)?.permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&copy, rights)?;
    Ok(copy)
}

/// Deletes the copies of `copy_to_read`. A copy that is open stays.
pub fn remove_copies() {
    remove_copies_in(&copies());
}

fn remove_copies_in(copies: &Path) {
    let folders = std::fs::read_dir(copies).into_iter().flatten().flatten();
    for folder in folders {
        let files = std::fs::read_dir(folder.path()).into_iter().flatten();
        for file in files.flatten() {
            // Windows deletes no file that is read-only.
            #[cfg(windows)]
            if let Ok(meta) = file.metadata() {
                let mut rights = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                rights.set_readonly(false);
                let _ = std::fs::set_permissions(file.path(), rights);
            }
            let _ = std::fs::remove_file(file.path());
        }
        let _ = std::fs::remove_dir(folder.path());
    }
}

/// The files that the user opened from the view. A saved change syncs soon,
/// not at the next interval.
#[derive(Default)]
pub struct Edits {
    files: HashMap<PathBuf, Edit>,
}

struct Edit {
    account: String,
    last: Option<(u64, std::time::SystemTime)>,
    /// The moment of the last change that no sync has yet.
    changed: Option<Instant>,
}

/// An editor can write a file in more steps.
const QUIET: Duration = Duration::from_secs(2);

impl Edits {
    pub fn watch(&mut self, account: &str, file: &Path) {
        self.files.entry(file.to_path_buf()).or_insert(Edit {
            account: account.to_string(),
            last: version(file),
            changed: None,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The accounts with a saved change that is `QUIET` old now, each one
    /// time for each change.
    pub fn to_sync(&mut self, now: Instant) -> HashSet<String> {
        let mut accounts = HashSet::new();
        for (file, edit) in &mut self.files {
            // An editor can delete the file and make it again.
            let Some(version) = version(file) else {
                continue;
            };
            if edit.last != Some(version) {
                edit.last = Some(version);
                edit.changed = Some(now);
            } else if edit.changed.is_some_and(|at| now - at >= QUIET) {
                edit.changed = None;
                accounts.insert(edit.account.clone());
            }
        }
        accounts
    }
}

fn version(file: &Path) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const FIRM: &str = "documents@x.test";

    #[test]
    fn a_copy_to_read_is_no_file_to_edit() {
        let dir = std::env::temp_dir().join(format!("copies-{}", std::process::id()));
        let file = dir.join("Lease.docx");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "text").unwrap();
        let copies = dir.join("copies");
        let copy = copy_to_read_in(&copies, &file, "Lease (copy).docx").unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "text");
        assert!(fs::metadata(&copy).unwrap().permissions().readonly());
        assert!(!fs::metadata(&file).unwrap().permissions().readonly());
        remove_copies_in(&copies);
        assert!(!copy.exists() && file.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    /// A Deskwork account in an empty folder, with these files on the disk.
    fn account(test: &str, files: &[&str]) -> Account {
        let dir = std::env::temp_dir().join(format!("drivecraft-browse-{test}"));
        let _ = fs::remove_dir_all(&dir);
        for file in files {
            let file = dir.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let placeholder = file.to_string_lossy().ends_with(SUFFIX);
            fs::write(&file, if placeholder { "" } else { "text" }).unwrap();
        }
        Account {
            id: "deskwork".into(),
            provider: "deskwork".into(),
            local_dir: dir,
            ..Account::default()
        }
    }

    fn time(text: &str) -> jiff::Timestamp {
        text.parse().unwrap()
    }

    fn matter(name: &str) -> String {
        format!("{FIRM}/Matters/{name}")
    }

    /// One matter with files of each kind, one closed matter, and an own
    /// drive.
    fn firm(test: &str) -> (Account, Known) {
        let a = account(
            test,
            &[
                &matter("M-1042 Harper/sent.docx"),
                &matter("M-1042 Harper/edited.docx"),
                &matter("M-1042 Harper/new.docx"),
                &matter("M-1042 Harper/online.pdf.drivecraft"),
                &matter("M-1042 Harper/Invoices/i.pdf.drivecraft"),
                &matter("M-1042 Harper/~$sent.docx"),
                &matter("M-1042 Harper/.online.pdf.partial.drivecraft"),
                &matter("M-104 Other/x.docx"),
                &matter("M-1051 Osei.drivecraft"),
                &matter("loose.txt"),
                &format!("{FIRM}/Recycle bin/x"),
                "sam@x.test/own.txt",
                "root.txt",
            ],
        );
        let sent = ondemand::stamp(&a.local_dir, &matter("M-1042 Harper/sent.docx"))
            .unwrap()
            .version()
            .unwrap();
        let here = HashMap::from([
            (matter("M-1042 Harper/sent.docx"), sent),
            (
                matter("M-1042 Harper/edited.docx"),
                (4, time("2026-12-01T10:00:00Z")),
            ),
            (
                matter("M-104 Other/x.docx"),
                (4, time("2026-12-05T10:00:00Z")),
            ),
            // Deleted here after the last sync.
            (
                matter("M-1042 Harper/gone.docx"),
                (4, time("2099-01-01T10:00:00Z")),
            ),
        ]);
        let mut state = OnDemand::default();
        for (path, day) in [("online.pdf", "03"), ("Invoices/i.pdf", "02")] {
            let path = matter(&format!("M-1042 Harper/{path}"));
            let version = (900, format!("2026-12-{day}T10:00:00Z"));
            state.online_versions.insert(path.clone(), version);
            state.online_files.insert(path);
        }
        state.closed_folders.insert(matter("M-1051 Osei"));
        let known = Known::new(here, &state);
        (a, known)
    }

    #[test]
    fn a_folder_shows_where_each_file_is() {
        let (a, known) = firm("list");
        let items = known.list(&a, &matter("M-1042 Harper")).unwrap();
        let show = |i: &Item| (i.name.clone(), i.folder, i.place, i.placeholder);
        let shown: Vec<_> = items.iter().map(show).collect();
        assert_eq!(
            shown,
            [
                ("Invoices".into(), true, Place::Online, false),
                ("edited.docx".into(), false, Place::ToSend, false),
                ("new.docx".into(), false, Place::ToSend, false),
                ("online.pdf".into(), false, Place::Online, true),
                ("sent.docx".into(), false, Place::Here, false),
            ]
        );
        assert_eq!(items[3].size, Some(900));
        assert_eq!(items[3].modified, Some(time("2026-12-03T10:00:00Z")));
        assert_eq!(items[0].modified, Some(time("2026-12-02T10:00:00Z")));
        let file = items[3].on_disk(&a);
        assert!(file.is_file() && file.to_string_lossy().ends_with(".pdf.drivecraft"));
        // The bin of a drive is not in the list.
        let names: Vec<String> = known
            .list(&a, FIRM)
            .unwrap()
            .into_iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(names, ["Matters"]);
        assert!(known.list(&a, "missing").is_err());
    }

    #[test]
    fn the_matters_have_numbers_and_places() {
        let (a, known) = firm("matters");
        let drives = drives(&a);
        assert_eq!(drives.firm.as_deref(), Some(FIRM));
        assert_eq!(drives.own, ["sam@x.test"]);
        assert!(!drives.matters_closed);
        let matters = known.matters(&a, FIRM);
        let mut shown: Vec<_> = matters
            .iter()
            .map(|m| (m.number.as_str(), m.title.as_str(), m.item.place))
            .collect();
        shown.sort_by_key(|m| m.0);
        // The files of M-1042 are not files of M-104.
        assert_eq!(
            shown,
            [
                ("M-104", "Other", Place::Here),
                ("M-1042", "Harper", Place::Some),
                ("M-1051", "Osei", Place::Online),
            ]
        );
    }

    /// A person can have a folder with this name in the own drive too. The
    /// hub makes `Matters` and `Team` in the drive of the firm.
    #[test]
    fn an_own_matters_folder_is_not_the_firm() {
        for team in ["Team/rota.xlsx", "Team.drivecraft"] {
            let a = account(
                "own-matters",
                &[
                    "anna@x.test/Matters/M-1 A/a",
                    "documents@x.test/Matters/M-1042 B/b",
                    &format!("documents@x.test/{team}"),
                ],
            );
            let drives = drives(&a);
            assert_eq!(drives.firm.as_deref(), Some(FIRM), "{team}");
            assert_eq!(drives.own, ["anna@x.test"]);
        }
    }

    #[test]
    fn a_closed_matters_folder_is_known() {
        let a = account("closed", &[&format!("{FIRM}/Matters.drivecraft")]);
        let drives = drives(&a);
        assert_eq!(drives.firm.as_deref(), Some(FIRM));
        assert!(drives.matters_closed);
    }

    #[test]
    fn recent_files_and_names() {
        let (a, known) = firm("recent");
        let names = |items: Vec<Item>| -> Vec<String> {
            items.into_iter().map(|i| i.name).collect::<Vec<_>>()
        };
        assert_eq!(
            names(known.recent(&a, 3)),
            ["sent.docx", "x.docx", "online.pdf"],
            "a file that is deleted here does not show"
        );
        let harper = matter("M-1042 Harper");
        assert_eq!(names(known.find(&a, &harper, "PDF", 9)).len(), 2);
        assert_eq!(names(known.find(&a, &harper, "line on", 9)), ["online.pdf"]);
        assert!(known.find(&a, &harper, "x.docx", 9).is_empty(), "outside");
        assert!(known.find(&a, "", "harper", 9).is_empty(), "only the name");
        assert!(known.find(&a, "", " ", 9).is_empty());
    }

    #[test]
    fn matter_names_follow_the_rule_of_the_hub() {
        assert_eq!(matter_name("M-1042 A - will"), ("M-1042", "A - will"));
        assert_eq!(matter_name("M-1042"), ("M-1042", ""));
        for other in ["M-10 A", "M-1234567 A", "M-10x2 A", "Old cases"] {
            assert_eq!(matter_name(other), ("", other));
        }
    }

    #[test]
    fn a_rename_never_replaces_a_file() {
        let (a, known) = firm("rename");
        let folder = matter("M-1042 Harper");
        let items = known.list(&a, &folder).unwrap();
        let item = |name: &str| items.iter().find(|i| i.name == name).unwrap().clone();
        // A real file, and a file that is only online.
        for taken in ["SENT.docx", "online.pdf"] {
            let error = rename(&a, &item("new.docx"), taken).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{taken}");
        }
        let error = rename(&a, &item("online.pdf"), "sent.docx").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            rename(&a, &item("new.docx"), "New.docx").unwrap(),
            format!("{folder}/New.docx"),
            "a new letter case"
        );
        rename(&a, &item("online.pdf"), "Bundle.pdf").unwrap();
        let on_disk = a.local_dir.join(&folder).join("Bundle.pdf.drivecraft");
        assert!(on_disk.is_file(), "a placeholder stays one");
    }

    #[test]
    fn a_new_document_never_replaces_a_file() {
        let (a, _) = firm("new");
        let folder = matter("M-1042 Harper");
        let path = new_document(&a, &folder, "Will", NewKind::Document).unwrap();
        assert_eq!(path, format!("{folder}/Will.docx"));
        let bytes = fs::read(a.local_dir.join(&path)).unwrap();
        assert!(bytes.starts_with(b"PK"));
        for (name, kind) in [
            ("will", NewKind::Document),
            ("online.pdf", NewKind::Folder),
            ("invoices", NewKind::Folder),
        ] {
            let error = new_document(&a, &folder, name, kind).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{name}");
        }
        let path = new_document(&a, &folder, "Drafts", NewKind::Folder).unwrap();
        assert!(a.local_dir.join(path).is_dir());
        assert!(new_document(&a, "../..", "x", NewKind::Document).is_err());
    }

    #[test]
    fn names_work_on_each_computer_of_the_firm() {
        assert_eq!(check_name("  Lease v2 "), Ok("Lease v2".into()));
        assert_eq!(check_name(" "), Err(BadName::Empty));
        for name in ["a/b", r"a\b", "a:b", "why?", "a\nb"] {
            assert_eq!(check_name(name), Err(BadName::Character), "{name}");
        }
        for name in [
            "a.",
            ".a",
            "x.drivecraft",
            "~$x",
            "con",
            "Com1.txt",
            "recycle bin",
        ] {
            assert_eq!(check_name(name), Err(BadName::Refused), "{name}");
        }
        for name in ["Contract", "Compass", "été"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        assert_eq!(with_ending("Lease", "old.docx"), "Lease.docx");
        assert_eq!(with_ending("Lease.DOCX", "old.docx"), "Lease.DOCX");
        assert_eq!(with_ending("Lease v2.1", "old.docx"), "Lease v2.1.docx");
        assert_eq!(with_ending("Notes", "README"), "Notes");
    }

    #[test]
    fn a_saved_file_syncs_after_the_editor_is_quiet() {
        let a = account("edits", &["a.docx"]);
        let file = a.local_dir.join("a.docx");
        let mut edits = Edits::default();
        edits.watch("deskwork", &file);
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        assert!(edits.to_sync(at(0)).is_empty(), "no change");
        assert!(edits.to_sync(at(9)).is_empty());
        fs::write(&file, "longer text").unwrap();
        assert!(edits.to_sync(at(10)).is_empty(), "just now");
        fs::write(&file, "longer text again").unwrap();
        assert!(edits.to_sync(at(11)).is_empty(), "the editor still writes");
        assert!(edits.to_sync(at(12)).is_empty());
        assert_eq!(edits.to_sync(at(13)), ["deskwork".to_string()].into());
        assert!(edits.to_sync(at(20)).is_empty(), "one time");
        // The editor replaces the file.
        fs::remove_file(&file).unwrap();
        assert!(edits.to_sync(at(21)).is_empty());
        fs::write(&file, "new").unwrap();
        assert!(edits.to_sync(at(22)).is_empty());
        assert_eq!(edits.to_sync(at(24)).len(), 1);
    }
}
