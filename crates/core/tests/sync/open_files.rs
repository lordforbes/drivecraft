//! "Jo has this open" (`open_files.rs`): each DriveCraft leaves a marker in
//! the drive of the firm while a person has a file open.

use std::time::{Duration, SystemTime};

use drivecraft_core::open_files::{FOLDER, key};

use crate::host::{Cmd, Ev};
use crate::support::{Drive, Online};

const FIRM: &str = "documents@x.test";
const OWN: &str = "sam@x.test";

fn drive() -> Drive {
    let mut d = Drive::new(Online::Deskwork, |a| {
        a.pinned = [OWN.to_string(), FIRM.to_string()].into();
        a.online_only.clear();
    });
    d.put_online(&lease(), "lease", 10_000);
    d.put_online(&format!("{OWN}/note.txt"), "note", 10_000);
    d.first_sync();
    d
}

fn lease() -> String {
    format!("{FIRM}/Matters/M-1042 X/Lease.docx")
}

/// The marker of another person, `age` seconds old.
fn marker(d: &Drive, path: &str, by: &str, age: u64) {
    let folder = d.online_path(&format!("{FIRM}/{FOLDER}"));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{} {by}", key(path)));
    std::fs::write(&file, "1").unwrap();
    let time = SystemTime::now() - Duration::from_secs(age);
    let file = std::fs::File::options().write(true).open(file).unwrap();
    file.set_modified(time).unwrap();
}

/// The markers online, without the one that asks for the time.
fn markers(d: &Drive) -> Vec<String> {
    let folder = d.online_path(&format!("{FIRM}/{FOLDER}"));
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names.filter(|n| !n.starts_with("clock")).collect();
    names.sort();
    names
}

/// The people who have a file open, for the engine.
fn hold(d: &mut Drive, path: &str) -> Vec<String> {
    let id = d.id();
    d.send(Cmd::Hold(id, path.to_string()));
    let (asked, path) = (Some(path.to_string()), key(path));
    d.wait("who has it open", |ev| match ev {
        Ev::Open(held, open, _) if *held == asked => {
            let open = open.iter().filter(|(k, _)| *k == path);
            Some(open.map(|(_, by)| by.clone()).collect())
        }
        _ => None,
    })
}

#[test]
fn a_file_that_nobody_has_open_gets_my_marker() {
    let mut d = drive();
    assert!(hold(&mut d, &lease()).is_empty());
    assert_eq!(markers(&d), [format!("{} user", key(&lease()))]);
    let id = d.id();
    d.send(Cmd::Release(id, lease()));
    d.sync().ok();
    assert!(markers(&d).is_empty());
}

#[test]
fn a_file_that_a_colleague_has_open_says_who() {
    let mut d = drive();
    marker(&d, &lease(), "jo", 30);
    marker(
        &d,
        &format!("{FIRM}/Matters/M-1042 X/Other.docx"),
        "kim",
        30,
    );
    assert_eq!(hold(&mut d, &lease()), ["jo"]);
}

/// A computer that sleeps or crashed renews no marker.
#[test]
fn an_old_marker_does_not_count() {
    let mut d = drive();
    marker(&d, &lease(), "jo", 6 * 60);
    assert!(hold(&mut d, &lease()).is_empty());
}

/// The next look removes a marker that nobody will remove.
#[test]
fn a_marker_from_another_day_goes() {
    let mut d = drive();
    marker(&d, &lease(), "jo", 2 * 24 * 3600);
    assert!(hold(&mut d, &lease()).is_empty());
    assert_eq!(markers(&d), [format!("{} user", key(&lease()))]);
}

/// The markers are no documents: they do not come to this computer, and a
/// sync does not delete them.
#[test]
fn the_markers_do_not_sync() {
    let mut d = drive();
    marker(&d, &lease(), "jo", 30);
    d.put_online(&format!("{FIRM}/Matters/M-1042 X/new.txt"), "new", 5);
    d.sync().ok();
    d.sync().ok();
    assert!(d.here().keys().any(|p| p.ends_with("new.txt")));
    assert!(!d.here_path(&format!("{FIRM}/{FOLDER}")).exists());
    assert_eq!(markers(&d).len(), 1);
}

#[test]
fn a_stop_of_drivecraft_removes_my_markers() {
    let mut d = drive();
    hold(&mut d, &lease());
    d.take_host().quit();
    assert!(markers(&d).is_empty());
}

/// A colleague saved the file and closed it, and no sync ran after that. An
/// edit of the version here would make a conflict copy.
#[test]
fn a_file_with_another_version_online_says_so() {
    let mut d = drive();
    let other = |d: &mut Drive, path: &str| {
        let id = d.id();
        d.send(Cmd::Hold(id, path.to_string()));
        d.wait("the version", |ev| match ev {
            Ev::Open(Some(held), _, other) if held == path => Some(*other),
            _ => None,
        })
    };
    assert!(!other(&mut d, &lease()));
    d.put_online(&lease(), "LEASE", 5); // The same size.
    assert!(other(&mut d, &lease()));
    d.sync().ok();
    assert!(!other(&mut d, &lease()));
    // A file that is new here is not online.
    let new = format!("{FIRM}/Matters/M-1042 X/New.docx");
    d.put_here(&new, "new", 5);
    assert!(!other(&mut d, &new));
}
