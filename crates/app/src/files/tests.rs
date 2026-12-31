//! The Files view with demo data: clicks, and the pages for the screenshots.

use super::*;
use crate::preview::{demo_app, english};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

const FIRM: &str = "documents@firm.test";

fn ago(hours: i64) -> Option<jiff::Timestamp> {
    Some(jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours))
}

fn item(path: &str, size: Option<u64>, hours: i64, place: Place) -> Item {
    Item {
        name: path.rsplit('/').next().unwrap().into(),
        path: path.into(),
        folder: size.is_none(),
        size,
        modified: ago(hours),
        place,
        placeholder: place == Place::Online && size.is_some(),
    }
}

fn harper(name: &str) -> String {
    format!("{FIRM}/Matters/M-1042 Test Harper - will/{name}")
}

/// The demo accounts, and before them a Deskwork account.
fn with_firm(view: View, loaded: Loaded) -> App {
    let mut app = demo_app(Page::Files);
    app.new_folders.clear();
    let settings = app.settings.as_mut().unwrap();
    settings.accounts.insert(
        0,
        Account {
            id: "deskwork".into(),
            name: "Deskwork".into(),
            provider: "deskwork".into(),
            local_dir: "/home/demo/DriveCraft/Deskwork".into(),
            online_only: [FIRM.to_string()].into(),
            pinned: ["sam@firm.test".to_string()].into(),
            ..Account::default()
        },
    );
    settings
        .accounts
        .iter_mut()
        .for_each(|a| a.awaiting_selection = false);
    app.files.demo = true;
    app.files.go(view);
    app.files.loaded = Some(Loaded {
        drives: Drives {
            firm: Some(FIRM.into()),
            own: vec!["sam@firm.test".into()],
            matters_closed: false,
        },
        ..loaded
    });
    app
}

fn matters_view() -> View {
    View::Matters {
        account: "deskwork".into(),
    }
}

fn matters_app() -> App {
    let matters = [
        ("M-1042 Test Harper - will", 2, Place::Some),
        ("M-1053 Test Adeyemi - will", 5, Place::Online),
        ("M-1051 Test Osei - probate", 30, Place::Here),
        ("M-1047 Test Penrose - Unit 7 lease", 60, Place::Online),
    ];
    let matters = matters.map(|(name, hours, place)| {
        let (number, title) = browse::matter_name(name);
        Matter {
            number: number.into(),
            title: title.into(),
            item: item(&format!("{FIRM}/Matters/{name}"), None, hours, place),
        }
    });
    let loaded = Loaded {
        matters: matters.into(),
        ..Loaded::default()
    };
    let mut app = with_firm(matters_view(), loaded);
    for name in ["M-1042 Test Harper - will", "M-1051 Test Osei - probate"] {
        let pin = format!("deskwork\n{FIRM}/Matters/{name}");
        app.files.pins.insert(pin);
    }
    app
}

fn matter_app() -> App {
    let file = |name: &str, size, hours, place| item(&harper(name), Some(size), hours, place);
    let items = vec![
        item(&harper("From clients"), None, 70, Place::Here),
        item(&harper("Invoices"), None, 28, Place::Some),
        file("Bundle Harper v Penrose.pdf", 2_516_582, 29, Place::Online),
        file("Fee schedule.xlsx", 19_456, 30, Place::Here),
        file("Lease Unit 7 v2.docx", 41_984, 31, Place::Here),
        file("Letter of engagement.docx", 7_168, 0, Place::ToSend),
    ];
    let view = View::Folder {
        account: "deskwork".into(),
        path: harper("").trim_end_matches('/').into(),
    };
    let loaded = Loaded {
        items,
        ..Loaded::default()
    };
    let mut app = with_firm(view, loaded);
    app.files.selected = Some(harper("Lease Unit 7 v2.docx"));
    app
}

/// Jo has the selected lease open, and Kim the fee schedule.
fn open_app() -> App {
    let mut app = matter_app();
    app.files.open = vec![
        by("Lease Unit 7 v2.docx", "jo"),
        by("Fee schedule.xlsx", "kim"),
    ];
    app
}

fn by(name: &str, who: &str) -> OpenFile {
    OpenFile {
        key: open_files::key(&harper(name)),
        by: who.into(),
    }
}

fn lease() -> Opening {
    let path = harper("Lease Unit 7 v2.docx");
    Opening {
        account: "deskwork".into(),
        file: Path::new("/home/demo/DriveCraft/Deskwork").join(&path),
        path,
    }
}

fn busy_app() -> App {
    let mut app = open_app();
    let who = vec!["jo".to_string()];
    app.files.dialog = Some(Dialog::Busy { file: lease(), who });
    app
}

fn bin_app() -> App {
    let view = View::Bin {
        account: "deskwork".into(),
    };
    let mut app = with_firm(view, Loaded::default());
    let deleted = |name: &str, by: &str, hours| Deleted {
        in_bin: format!("{FIRM}/Recycle bin/x {by}/{name}"),
        path: harper(name),
        deleted: ago(hours).unwrap(),
        by: by.into(),
        size: 7_000,
    };
    app.files.bin = Some(Ok(vec![
        deleted("Lease Unit 7 v1.docx", "sam", 3),
        deleted("Old invoice.pdf", "jo", 50),
    ]));
    app
}

/// Each page of the view, for the screenshots.
pub fn demos() -> Vec<(&'static str, App)> {
    let mut rename = matter_app();
    let lease = rename.files.loaded.as_ref().unwrap().items[4].clone();
    rename.files.dialog = Some(Dialog::Rename {
        item: lease,
        name: "Lease Unit 7 v2".into(),
    });
    rename.files.problem = Some(t("This name exists already. Type a different name.").into());
    let view = View::Folder {
        account: "onedrive".into(),
        path: String::new(),
    };
    let loaded = Loaded {
        items: vec![
            item("Documents", None, 20, Place::Here),
            item("Music", None, 900, Place::Online),
            item("Notes.md", Some(812), 1, Place::Here),
        ],
        ..Loaded::default()
    };
    vec![
        ("files-matters", matters_app()),
        ("files-matter", matter_app()),
        ("files-bin", bin_app()),
        ("files-rename", rename),
        ("files-open", open_app()),
        ("files-busy", busy_app()),
        ("files-account", with_firm(view, loaded)),
    ]
}

type Commands = std::sync::mpsc::Receiver<Command>;

fn harness<'a>(mut app: App) -> (Harness<'a, App>, Commands) {
    english();
    let (tx, commands) = channel();
    app.engine.tx = tx;
    let mut harness = Harness::builder()
        .with_size(vec2(1080.0, 700.0))
        .build_ui_state(
            |ui, app: &mut App| {
                crate::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    harness.run_steps(5);
    (harness, commands)
}

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_steps(5);
}

#[test]
fn a_matter_opens_its_folder() {
    let (mut h, _commands) = harness(matters_app());
    click(&mut h, "M-1053 Test Adeyemi - will");
    let expected = View::Folder {
        account: "deskwork".into(),
        path: format!("{FIRM}/Matters/M-1053 Test Adeyemi - will"),
    };
    assert_eq!(h.state().files.view, Some(expected));
    click(&mut h, "All matters");
    assert_eq!(h.state().files.view, Some(matters_view()));
}

#[test]
fn the_search_field_filters_the_matters() {
    let mut app = matters_app();
    app.files.query = "penrose lease".into();
    let (h, _commands) = harness(app);
    let shows = |name: &str| h.query_by_label(name).is_some();
    assert!(shows("M-1047 Test Penrose - Unit 7 lease"));
    assert!(!shows("M-1053 Test Adeyemi - will"));
}

#[test]
fn the_actions_of_a_file_go_to_the_engine() {
    let (mut h, commands) = harness(matter_app());
    click(&mut h, "Share with the client");
    let account = Path::new("/home/demo/DriveCraft/Deskwork");
    match commands.try_iter().last() {
        Some(Command::ShareFile { file, .. }) => {
            assert_eq!(file, account.join(harper("Lease Unit 7 v2.docx")));
        }
        _ => panic!("no share"),
    }
    click(&mut h, "Ask Legwork about it");
    assert!(matches!(
        commands.try_iter().last(),
        Some(Command::OpenMatter { legwork: true, .. })
    ));
    // A file that is only online downloads first, one time.
    click(&mut h, "Bundle Harper v Penrose.pdf, Online");
    // "Edit in PdfCraft" on a computer that has it.
    let bundle = item(
        &harper("Bundle Harper v Penrose.pdf"),
        Some(1),
        1,
        Place::Online,
    );
    for _ in 0..2 {
        click(&mut h, &open_label(&bundle));
    }
    let opened = |c: &Command| matches!(c, Command::OpenPlaceholder(_));
    assert_eq!(commands.try_iter().filter(opened).count(), 1);
}

/// A delete asks first.
#[test]
fn a_delete_waits_for_the_answer() {
    let (mut h, commands) = harness(matter_app());
    let deleted = || {
        commands.try_iter().find_map(|c| match c {
            Command::DeleteFiles { files, .. } => Some(files),
            _ => None,
        })
    };
    click(&mut h, "Delete");
    assert!(h.state().files.dialog.is_some());
    assert_eq!(deleted(), None);
    h.get_all_by_label("Delete").last().unwrap().click();
    h.run_steps(5);
    assert_eq!(deleted(), Some(vec![harper("Lease Unit 7 v2.docx")]));
    assert!(h.state().files.dialog.is_none());
}

#[test]
fn the_bin_restores_a_file() {
    let (mut h, commands) = harness(bin_app());
    h.get_all_by_label("Restore").next().unwrap().click();
    h.run_steps(5);
    let restored = commands.try_iter().find_map(|c| match c {
        Command::RestoreDeleted { files, .. } => Some(files),
        _ => None,
    });
    let file = format!("{FIRM}/Recycle bin/x sam/Lease Unit 7 v1.docx");
    assert_eq!(restored, Some(vec![file]));
}

/// The hub and the other staff know a matter by its folder.
#[test]
fn the_folder_of_a_matter_has_no_rename() {
    english();
    let account = Account {
        provider: "deskwork".into(),
        ..Account::default()
    };
    let has = |path: &str, size| {
        let list = actions(&account, &item(path, size, 1, Place::Here));
        list.iter().any(|(_, label, _)| label == t("Rename"))
    };
    assert!(!has(&format!("{FIRM}/Matters/M-1042 A"), None));
    assert!(!has(&format!("{FIRM}/Team"), None));
    assert!(has(&format!("{FIRM}/Matters/M-1042 A/Drafts"), None));
    assert!(has(&format!("{FIRM}/Team/a.docx"), Some(1)));
    assert!(has("sam@firm.test/Notes.docx", Some(1)));
}

/// A new folder on the disk: the view reads the disk again and shows it, and
/// the account syncs.
#[test]
fn a_new_folder_shows_and_syncs() {
    let dir = std::env::temp_dir().join("drivecraft-files-view");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sam@firm.test")).unwrap();
    let mut app = matters_app();
    app.files.demo = false;
    app.settings.as_mut().unwrap().accounts[0].local_dir = dir.clone();
    app.files.go(View::Folder {
        account: "deskwork".into(),
        path: "sam@firm.test".into(),
    });
    app.files.loaded = None;
    app.files.dialog = Some(Dialog::New {
        kind: NewKind::Folder,
        name: "Drafts".into(),
    });
    let (mut h, commands) = harness(app);
    click(&mut h, "Create");
    assert!(dir.join("sam@firm.test/Drafts").is_dir());
    let syncs = |c: Command| matches!(c, Command::SyncAccount(_));
    assert!(commands.try_iter().any(syncs));
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(2);
        if h.query_by_label("Drafts, ").is_some() {
            return;
        }
    }
    panic!("the new folder does not show");
}

/// The user edits the lease. Gives the harness after the answer of the engine
/// that `open` files are open.
fn edit_lease<'a>(open: Vec<OpenFile>) -> (Harness<'a, App>, Commands) {
    let (mut h, commands) = harness(matter_app());
    click(&mut h, &open_label(&lease_item()));
    assert!(h.state().files.started.is_empty(), "it asks first");
    let holds = |c| matches!(c, Command::HoldFile { path, .. } if path == lease().path);
    assert!(commands.try_iter().any(holds));
    let path = lease().path;
    h.state_mut()
        .open_files_came("deskwork", Some(&path), open, false);
    h.run_steps(5);
    (h, commands)
}

fn lease_item() -> Item {
    item(&lease().path, Some(1), 1, Place::Here)
}

fn releases(commands: &Commands) -> bool {
    let released = |c| matches!(c, Command::ReleaseFile { path, .. } if path == lease().path);
    commands.try_iter().any(released)
}

#[test]
fn a_file_that_nobody_has_open_opens() {
    let (h, commands) = edit_lease(vec![by("Fee schedule.xlsx", "kim")]);
    assert_eq!(h.state().files.started, [lease().file]);
    assert!(h.state().files.dialog.is_none());
    assert!(h.state().files.holding.has("deskwork", &lease().path));
    assert!(!releases(&commands));
}

#[test]
fn a_file_that_jo_has_open_asks() {
    let (mut h, commands) = edit_lease(vec![by("Lease Unit 7 v2.docx", "jo")]);
    assert!(h.state().files.started.is_empty());
    assert!(h.query_all_by_label("jo has this open").next().is_some());
    click(&mut h, "Cancel");
    assert!(h.state().files.started.is_empty());
    assert!(h.state().files.dialog.is_none());
    assert!(releases(&commands), "I do not have it open");

    let (mut h, commands) = edit_lease(vec![by("Lease Unit 7 v2.docx", "jo")]);
    click(&mut h, "Edit anyway");
    assert_eq!(h.state().files.started, [lease().file]);
    assert!(!releases(&commands));
}

/// Without a connection, no answer comes.
#[test]
fn a_file_opens_without_an_answer() {
    let (mut h, _commands) = harness(matter_app());
    click(&mut h, &open_label(&lease_item()));
    let asking = h.state_mut().files.asking.as_mut().unwrap();
    asking.1 = Instant::now().checked_sub(PATIENCE * 2).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().sync_edits(&ctx);
    assert_eq!(h.state().files.started, [lease().file]);
}

/// The answer for a file that the user wanted before opens nothing.
#[test]
fn only_the_last_file_opens() {
    let (mut h, commands) = harness(matter_app());
    click(&mut h, &open_label(&lease_item()));
    click(&mut h, "Fee schedule.xlsx, Here");
    let fees = harper("Fee schedule.xlsx");
    click(&mut h, &open_label(&item(&fees, Some(1), 1, Place::Here)));
    assert!(releases(&commands));
    let path = lease().path;
    h.state_mut()
        .open_files_came("deskwork", Some(&path), Vec::new(), false);
    assert!(h.state().files.started.is_empty());
}

#[test]
fn the_list_says_who_has_a_file_open() {
    let (h, commands) = harness(open_app());
    assert!(
        h.query_by_label("Fee schedule.xlsx, kim has this open")
            .is_some()
    );
    let looks =
        |c: &Command| matches!(c, Command::LookOpenFiles { path, .. } if path.starts_with(FIRM));
    assert_eq!(commands.try_iter().filter(looks).count(), 1);
}

/// Jo saved the lease and closed it. The last version comes first.
#[test]
fn a_file_with_another_version_online_opens_after_the_sync() {
    let (mut h, commands) = harness(matter_app());
    click(&mut h, &open_label(&lease_item()));
    let path = lease().path;
    h.state_mut()
        .open_files_came("deskwork", Some(&path), Vec::new(), true);
    assert!(h.state().files.started.is_empty());
    let syncs = |c| matches!(c, Command::SyncAccount(id) if id == "deskwork");
    assert!(commands.try_iter().any(syncs));
    h.state_mut().open_after_sync("onedrive");
    assert!(h.state().files.started.is_empty());
    h.state_mut().open_after_sync("deskwork");
    assert_eq!(h.state().files.started, [lease().file]);
}

/// When a colleague closes a file, a sync brings the last version.
#[test]
fn a_file_that_a_colleague_closes_syncs() {
    let (mut h, commands) = harness(open_app());
    let left = vec![by("Lease Unit 7 v2.docx", "jo")];
    let syncs = |c: Command| matches!(c, Command::SyncAccount(_));
    h.state_mut()
        .open_files_came("deskwork", None, open_app().files.open, false);
    assert!(!commands.try_iter().any(syncs));
    h.state_mut().open_files_came("deskwork", None, left, false);
    assert!(commands.try_iter().any(syncs));
}
