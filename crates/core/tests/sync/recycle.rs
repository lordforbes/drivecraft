//! The recycle bin of Deskwork (`recycle.rs`): Stalwart has no trash, so a
//! file that the user deletes moves to a bin in its own drive.

use std::collections::BTreeMap;

use crate::host::{Cmd, Ev};
use crate::support::{Drive, Files, Online};

const FIRM: &str = "documents@x.test";
const OWN: &str = "sam@x.test";

/// The firm's drive is on demand or on, the own drive is on.
fn drive(on_demand: bool) -> Drive {
    let mut d = Drive::new(Online::Deskwork, |a| {
        a.pinned = [OWN.to_string()].into();
        a.online_only.clear();
        match on_demand {
            true => a.online_only.insert(FIRM.into()),
            false => a.pinned.insert(FIRM.into()),
        };
    });
    for name in ["a", "b", "c", "d"] {
        for folder in [format!("{FIRM}/Matters/M-1042 X"), OWN.to_string()] {
            d.put_online(&format!("{folder}/{name}.txt"), name, 10_000);
        }
    }
    d.first_sync();
    d
}

fn matter(name: &str) -> String {
    format!("{FIRM}/Matters/M-1042 X/{name}")
}

/// The files in the bins: the drive and the first path, with the text.
fn bin(d: &Drive) -> Files {
    let files = d.online().into_iter();
    files
        .filter_map(|(path, text)| {
            let (drive, rest) = path.split_once("/Recycle bin/")?;
            let (stamp, first) = rest.split_once('/')?;
            assert!(stamp.len() > 17, "{stamp}");
            Some((format!("{drive}/{first}"), text))
        })
        .collect()
}

fn files(list: &[(String, &str)]) -> Files {
    let list = list.iter().map(|(p, t)| (p.clone(), t.to_string()));
    list.collect::<BTreeMap<_, _>>()
}

#[test]
fn a_delete_in_a_folder_that_is_on_goes_to_the_bin_of_its_drive() {
    let mut d = drive(false);
    d.delete_here(&matter("a.txt"));
    d.delete_here(&format!("{OWN}/b.txt"));
    d.sync().ok();
    let gone = files(&[(matter("a.txt"), "a"), (format!("{OWN}/b.txt"), "b")]);
    assert_eq!(bin(&d), gone);
    assert!(!d.online().contains_key(&matter("a.txt")));
    assert!(!d.here().keys().any(|p| p.contains("Recycle bin")));
    d.check_settled();
}

/// The files of a folder, and then the empty folder goes.
#[test]
fn a_deleted_folder_goes_to_the_bin() {
    let mut d = drive(false);
    std::fs::remove_dir_all(d.here_path(&format!("{FIRM}/Matters/M-1042 X"))).unwrap();
    d.sync().ok();
    assert_eq!(bin(&d).len(), 4);
    assert!(!d.online_path(&format!("{FIRM}/Matters/M-1042 X")).exists());
    d.check_settled();
}

/// With a bin, DriveCraft does not ask about a few files.
#[test]
fn a_deleted_placeholder_and_a_deleted_file_on_demand_go_to_the_bin() {
    let mut d = drive(true);
    d.send(Cmd::Open(
        d.here_path(&format!("{FIRM}/Matters.drivecraft")),
    ));
    open(&mut d, &format!("{FIRM}/Matters"));
    d.send(Cmd::Open(
        d.here_path(&matter("").replace("X/", "X.drivecraft")),
    ));
    open(&mut d, matter("").trim_end_matches('/'));
    d.sync().ok();
    d.download(&[&matter("a.txt")]);
    d.sync().ok();
    d.delete_here(&matter("a.txt"));
    d.delete_here(&matter("b.txt.drivecraft"));
    d.sync().ok();
    d.sync().ok();
    assert_eq!(
        bin(&d),
        files(&[(matter("a.txt"), "a"), (matter("b.txt"), "b")])
    );
    assert!(d.pending_deletes().is_empty());
    assert!(!d.placeholders().iter().any(|p| p.contains("Recycle bin")));
    d.check_settled();
}

fn open(d: &mut Drive, path: &str) {
    let opened = d.here_path(path);
    d.wait("open folder", |ev| {
        (*ev == Ev::Opened(opened.clone())).then_some(())
    });
}

/// A folder on demand asks first, and then goes to the bin as one folder.
#[test]
fn a_deleted_folder_placeholder_asks_and_goes_to_the_bin() {
    let mut d = drive(true);
    d.delete_here(&format!("{FIRM}/Matters.drivecraft"));
    d.sync().ok();
    let asked = d.pending_deletes();
    assert_eq!(asked, [format!("{FIRM}/Matters")].into());
    assert!(bin(&d).is_empty());
    d.answer(asked, true);
    assert_eq!(bin(&d).len(), 4);
    assert_eq!(bin(&d)[&matter("a.txt")], "a");
}

/// Without the move to the bin, the file stays online: bisync must not
/// delete it.
#[test]
fn a_bin_that_does_not_work_keeps_the_file_online() {
    let mut d = drive(false);
    d.put_online(&format!("{FIRM}/Recycle bin"), "not a folder", 100);
    d.delete_here(&matter("a.txt"));
    assert!(!d.sync().ok);
    assert_eq!(d.online()[&matter("a.txt")], "a");
    d.delete_online(&format!("{FIRM}/Recycle bin"));
    d.sync().ok();
    assert_eq!(bin(&d), files(&[(matter("a.txt"), "a")]));
}

#[test]
fn a_file_that_changed_online_comes_back() {
    let mut d = drive(false);
    d.delete_here(&matter("a.txt"));
    d.put_online(&matter("a.txt"), "edited online", 100);
    d.sync().ok();
    assert!(bin(&d).is_empty());
    assert_eq!(d.here()[&matter("a.txt")], "edited online");
}

#[test]
fn a_rename_leaves_nothing_in_the_bin() {
    let mut d = drive(false);
    let (from, to) = (matter("a.txt"), matter("z.txt"));
    std::fs::rename(d.here_path(&from), d.here_path(&to)).unwrap();
    d.sync().ok();
    assert!(bin(&d).is_empty());
    assert_eq!(d.online()[&to], "a");
    assert!(!d.online().contains_key(&from));
}

/// A program or a mistake deleted most files: they stay online, as without
/// a bin.
#[test]
fn many_deletes_stop_the_sync() {
    let mut d = drive(false);
    for n in 0..60 {
        d.put_online(&matter(&format!("many-{n}.txt")), "m", 10_000);
    }
    d.sync().ok();
    let before = d.online();
    std::fs::remove_dir_all(d.here_path(&format!("{FIRM}/Matters"))).unwrap();
    assert!(!d.sync().ok);
    assert_eq!(d.online(), before);
}

#[test]
fn a_restored_file_comes_back() {
    let mut d = drive(false);
    d.delete_here(&matter("a.txt"));
    d.delete_here(&matter("b.txt"));
    d.sync().ok();
    // Another file has the name of `b.txt` now.
    d.put_here(&matter("b.txt"), "another", 50);
    d.sync().ok();
    let id = d.id();
    d.send(Cmd::ListDeleted(id.clone()));
    let mut deleted = d.wait("deleted files", |ev| match ev {
        Ev::Deleted(list) => Some(list.clone()),
        _ => None,
    });
    deleted.sort();
    let paths: Vec<&str> = deleted.iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(paths, [matter("a.txt"), matter("b.txt")]);
    let bins = deleted.iter().map(|(bin, _)| bin.clone()).collect();
    d.sync_after(Cmd::Restore(id, bins)).ok();
    assert!(bin(&d).is_empty());
    assert_eq!(d.here()[&matter("a.txt")], "a");
    assert_eq!(d.here()[&matter("b.txt")], "another");
    assert_eq!(d.here()[&matter("b (restored).txt")], "b");
    d.check_settled();
}

/// "Delete" in the Files view: a change that did not sync yet stays in the
/// Trash of this computer.
#[test]
fn a_delete_in_the_app_loses_no_version() {
    let mut d = drive(true);
    d.send(Cmd::Open(
        d.here_path(&format!("{FIRM}/Matters.drivecraft")),
    ));
    open(&mut d, &format!("{FIRM}/Matters"));
    d.send(Cmd::Open(
        d.here_path(&matter("").replace("X/", "X.drivecraft")),
    ));
    open(&mut d, matter("").trim_end_matches('/'));
    d.sync().ok();
    d.download(&[&matter("a.txt")]);
    d.sync().ok();
    d.put_here(&matter("a.txt"), "not sent yet", 50);
    let id = d.id();
    let gone = vec![matter("a.txt"), matter("b.txt"), "../outside".into()];
    d.sync_after(Cmd::Delete(id, gone)).ok();
    d.sync().ok();
    assert_eq!(
        bin(&d),
        files(&[(matter("a.txt"), "a"), (matter("b.txt"), "b")])
    );
    let trash: Vec<String> = d.trash().into_values().collect();
    assert_eq!(trash, ["not sent yet"]);
}
