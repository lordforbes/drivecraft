//! The Files view of this fork: the matters of the firm, or the folders of
//! an account, with the files in them.
//!
//! It shows the folder that DriveCraft keeps on this computer (`browse`), not
//! a remote folder. A thread reads the disk, so a large folder does not stop
//! the window. The view is in its own module, because the upstream DriveCraft
//! has no such view: `pages.rs` and `main.rs` only call it.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use drivecraft_core::browse::{
    self, BadName, Drives, Edits, Item, Known, Matter, NewKind, Place, check_name, with_ending,
};
use drivecraft_core::i18n::{self, t, tf};
use drivecraft_core::ondemand::parent;
use drivecraft_core::open_files::{self, OpenFile};
use drivecraft_core::recycle::{self, Deleted};
use drivecraft_core::{Account, Command, deskwork};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, RichText, ScrollArea, Sense,
    Stroke, Ui, pos2, vec2,
};

use crate::bidi::{self, Edges};
use crate::holding::Holding;
use crate::theme::{RADIUS, RADIUS_LG, Tokens, icon_font, medium, regular, semibold};
use crate::widgets::{self, card, danger, icon_button, nav_item, primary, secondary};
use crate::{App, Page, Status, craft, icons};

/// The view reads the disk again after this time.
const REFRESH: Duration = Duration::from_secs(2);
/// The view asks again which files other people have open after this time.
const LOOK: Duration = Duration::from_secs(20);
/// A file opens after this time, also when the sync before it does not end.
const SYNC: Duration = Duration::from_secs(60);
/// A file opens after this time, also when the engine gives no answer.
const PATIENCE: Duration = Duration::from_secs(6);
const RECENT: usize = 100;
const FOUND: usize = 200;
const ROW: f32 = 44.0;
/// The width of the part with the actions, and the least width of the page
/// that shows it beside the list.
const DETAILS: f32 = 232.0;
const WIDE: f32 = 600.0;

/// What the view shows. The account is the id.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Matters { account: String },
    Recent { account: String },
    Folder { account: String, path: String },
    Bin { account: String },
}

impl View {
    fn account(&self) -> &str {
        match self {
            View::Matters { account }
            | View::Recent { account }
            | View::Folder { account, .. }
            | View::Bin { account } => account,
        }
    }
}

/// What the thread read.
#[derive(Clone, Default)]
pub struct Loaded {
    pub drives: Drives,
    pub matters: Vec<Matter>,
    pub items: Vec<Item>,
    /// The folder does not exist, or DriveCraft cannot read it.
    pub failed: bool,
}

#[derive(Clone)]
enum Dialog {
    New {
        kind: NewKind,
        name: String,
    },
    Rename {
        item: Item,
        name: String,
    },
    Delete {
        item: Item,
    },
    /// Other people have the file open.
    Busy {
        file: Opening,
        who: Vec<String>,
    },
}

/// A file that the user wants to edit.
#[derive(Clone)]
struct Opening {
    account: String,
    path: String,
    file: PathBuf,
}

/// The state of the view.
#[derive(Default)]
pub struct Files {
    /// None before the first account comes.
    view: Option<View>,
    query: String,
    /// The path of the selected file.
    pub selected: Option<String>,
    pub loaded: Option<Loaded>,
    /// What `loaded` is about: the view and the words.
    loaded_for: Option<(View, String)>,
    loading: Option<(View, String, Receiver<Loaded>)>,
    loaded_at: Option<Instant>,
    /// Pinned matters: the id of the account, a line break, and the path.
    pins: BTreeSet<String>,
    /// The placeholders that the user opened here: they open in the view or in
    /// a Craft app, when their content is on this computer.
    opening: HashSet<(String, String)>,
    pub edits: Edits,
    /// The files that the user has open, for the other people.
    holding: Holding,
    /// The engine asks who has this file open.
    asking: Option<(Opening, Instant)>,
    /// This file has another version online: it opens after the sync.
    updating: Option<(Opening, Instant)>,
    /// The files that other people have open.
    open: Vec<OpenFile>,
    looked_at: Option<Instant>,
    /// The files that the tests open.
    #[cfg(test)]
    pub started: Vec<PathBuf>,
    dialog: Option<Dialog>,
    /// Why the last change was not possible.
    problem: Option<String>,
    pub bin: Option<Result<Vec<Deleted>, String>>,
    /// The engine lists the bin now.
    bin_asked: bool,
    /// For the screenshots: the view reads no disk.
    #[cfg(test)]
    pub demo: bool,
}

enum Do {
    Go(View),
    Select(String),
    Open(Item),
    Pin(String),
    Share(Item),
    Matter { path: String, legwork: bool },
    Show(Item),
    KeepHere(Item),
    KeepOnline(Item),
    Dialog(Dialog),
    ListBin,
    Restore(Vec<String>),
}

/// The Deskwork account, if this computer has one.
fn firm(app: &App) -> Option<&Account> {
    app.accounts().iter().find(|a| a.provider == "deskwork")
}

impl Files {
    pub fn load_pins(&mut self, stored: Option<&String>) {
        let pins = stored.and_then(|text| ron::from_str(text).ok());
        self.pins = pins.unwrap_or_default();
    }

    pub fn stored_pins(&self) -> String {
        ron::to_string(&self.pins).unwrap_or_default()
    }

    pub fn go(&mut self, view: View) {
        if matches!(view, View::Bin { .. }) {
            self.bin = None;
            self.bin_asked = false;
        }
        self.view = Some(view);
        self.query.clear();
        self.selected = None;
        self.problem = None;
    }

    fn is_pinned(&self, account: &str, path: &str) -> bool {
        self.pins.contains(&format!("{account}\n{path}"))
    }

    /// Takes the answer of the thread, and starts it again when the view, the
    /// words, or the files can be different.
    fn load(&mut self, a: &Account, view: &View, ctx: &egui::Context) {
        #[cfg(test)]
        if self.demo {
            return;
        }
        if let Some((of, words, answer)) = &self.loading {
            match answer.try_recv() {
                Ok(loaded) => {
                    self.loaded = Some(loaded);
                    self.loaded_for = Some((of.clone(), words.clone()));
                    self.loaded_at = Some(Instant::now());
                    self.loading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => self.loading = None,
            }
        }
        let wanted = (view.clone(), self.query.trim().to_string());
        let same = self.loaded_for.as_ref() == Some(&wanted);
        let fresh = self.loaded_at.is_some_and(|at| at.elapsed() < REFRESH);
        ctx.request_repaint_after(REFRESH);
        if same && fresh {
            return;
        }
        if self.loaded_for.as_ref().is_some_and(|(v, _)| v != view) {
            self.loaded = None; // Not the files of another folder.
        }
        let (tx, rx) = channel();
        let (a, (view, words)) = (a.clone(), wanted);
        self.loading = Some((view.clone(), words.clone(), rx));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(&a, &view, &words));
            ctx.request_repaint();
        });
    }

    /// The other people who have a file open.
    fn who(&self, path: &str) -> Vec<String> {
        if self.open.is_empty() {
            return Vec::new();
        }
        let key = open_files::key(path);
        let open = self.open.iter().filter(|o| o.key == key);
        open.map(|o| o.by.clone()).collect()
    }

    /// Reads the disk at once in the next frame, after a change.
    fn read_again(&mut self) {
        self.loaded_at = None;
    }
}

fn read(a: &Account, view: &View, words: &str) -> Loaded {
    let known = Known::load(a);
    let mut loaded = Loaded::default();
    if a.provider == "deskwork" {
        loaded.drives = browse::drives(a);
    }
    match view {
        View::Matters { .. } => {
            if let Some(firm) = &loaded.drives.firm {
                loaded.matters = known.matters(a, firm);
                loaded.items = known.find(a, firm, words, FOUND);
            }
        }
        View::Recent { .. } if words.is_empty() => loaded.items = known.recent(a, RECENT),
        View::Recent { .. } => loaded.items = known.find(a, "", words, FOUND),
        View::Folder { path, .. } if words.is_empty() => match known.list(a, path) {
            Ok(items) => loaded.items = items,
            Err(_) => loaded.failed = true,
        },
        View::Folder { path, .. } => loaded.items = known.find(a, path, words, FOUND),
        View::Bin { .. } => {}
    }
    loaded
}

impl App {
    /// The first view: the matters of the firm, else the first account.
    pub fn first_view(&self) -> Option<View> {
        if let Some(a) = firm(self).filter(|a| !a.awaiting_selection) {
            let account = a.id.clone();
            return Some(View::Matters { account });
        }
        let a = self.accounts().iter().find(|a| !a.awaiting_selection)?;
        Some(View::Folder {
            account: a.id.clone(),
            path: String::new(),
        })
    }

    /// The view, when its account is still there.
    fn view(&mut self) -> Option<View> {
        let there = |v: &View| self.account(v.account()).is_some();
        if !self.files.view.as_ref().is_some_and(there) {
            self.files.view = self.first_view();
        }
        self.files.view.clone()
    }

    /// `Event::PlaceholderOpened`: true when the user opened it in the view.
    pub fn opened_in_view(&mut self, id: &str, file: &Path) -> bool {
        let Some(a) = self.account(id) else {
            return false;
        };
        let Some(path) = drivecraft_core::ondemand::relative(&a.local_dir, file) else {
            return false;
        };
        if !self.files.opening.remove(&(id.to_string(), path.clone())) {
            return false;
        }
        self.files.read_again();
        if !file.is_dir() {
            self.edit(Opening {
                account: id.to_string(),
                path,
                file: file.to_path_buf(),
            });
        } else if self.files.view.as_ref().is_some_and(|v| match v {
            // The user can be in another folder now.
            View::Folder { account, path: at } => account == id && at == parent(&path),
            View::Matters { account } => account == id && parent(&path).ends_with(browse::MATTERS),
            _ => false,
        }) {
            self.files.go(View::Folder {
                account: id.to_string(),
                path,
            });
        }
        true
    }

    /// Syncs an account soon after the user saved a file that they opened in
    /// the view.
    pub fn sync_edits(&mut self, ctx: &egui::Context) {
        self.hold_files(ctx);
        if self.files.edits.is_empty() {
            return;
        }
        for id in self.files.edits.to_sync(Instant::now()) {
            self.sync_account(&id);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// Opens a file. When other people can edit it too, DriveCraft first asks
    /// who has it open (`open_files_came`).
    fn edit(&mut self, file: Opening) {
        let holds = self.files.holding.has(&file.account, &file.path);
        if holds || !self.is_shared(&file) {
            return self.open_now(&file);
        }
        // Only the last file that the user wants opens.
        let asked = self.files.asking.as_ref().or(self.files.updating.as_ref());
        if let Some((asked, _)) = asked {
            if asked.path == file.path {
                return; // A second click.
            }
            self.release(asked);
            self.files.updating = None;
        }
        self.engine.send(Command::HoldFile {
            account: file.account.clone(),
            path: file.path.clone(),
        });
        self.files.asking = Some((file, Instant::now()));
    }

    /// True for a file of a Craft app in a drive. The engine knows if other
    /// people have access to the drive.
    fn is_shared(&self, file: &Opening) -> bool {
        let deskwork = self.account(&file.account);
        deskwork.is_some_and(|a| a.provider == "deskwork")
            && file.path.split('/').next().is_some_and(|d| d.contains('@'))
            && craft::editor(&file.path).is_some()
    }

    fn open_now(&mut self, file: &Opening) {
        self.files.edits.watch(&file.account, &file.file);
        #[cfg(test)]
        self.files.started.push(file.file.clone());
        let app = craft::open(&file.file);
        if self.is_shared(file) {
            let files = &mut self.files.holding;
            files.add(&file.account, &file.path, &file.file, app);
        }
    }

    fn release(&self, file: &Opening) {
        self.engine.send(Command::ReleaseFile {
            account: file.account.clone(),
            path: file.path.clone(),
        });
    }

    /// `Event::OpenFiles`: the list, and the answer for the file that the user
    /// wants to edit.
    pub fn open_files_came(
        &mut self,
        account: &str,
        held: Option<&str>,
        open: Vec<OpenFile>,
        other_online: bool,
    ) {
        // A colleague closed a file: the last version comes with a sync.
        let closed = self.files.open.iter().any(|f| !open.contains(f));
        self.files.open = open;
        if closed {
            self.sync_account(account);
        }
        let is_it = |f: &Opening| f.account == account && Some(f.path.as_str()) == held;
        let Some((file, _)) = self.files.asking.take_if(|(f, _)| is_it(f)) else {
            return;
        };
        let who = self.files.who(&file.path);
        if who.is_empty() && other_online {
            self.sync_account(account);
            self.files.updating = Some((file, Instant::now()));
        } else if who.is_empty() {
            self.open_now(&file);
        } else {
            self.files.problem = None;
            self.files.dialog = Some(Dialog::Busy { file, who });
        }
    }

    /// `Event::SyncFinished`: opens the file that waits for its version
    /// online. After an error too: the user sees the error, and can work.
    pub fn open_after_sync(&mut self, account: &str) {
        let is_it = |(f, _): &mut (Opening, Instant)| f.account == account;
        if let Some((file, _)) = self.files.updating.take_if(is_it) {
            self.files.read_again();
            self.open_now(&file);
        }
    }

    fn hold_files(&mut self, ctx: &egui::Context) {
        let late = |(_, at): &mut (Opening, Instant)| at.elapsed() > SYNC;
        if let Some((file, _)) = self.files.updating.take_if(late) {
            self.open_now(&file);
        }
        let late = |(_, at): &mut (Opening, Instant)| at.elapsed() > PATIENCE;
        if let Some((file, _)) = self.files.asking.take_if(late) {
            self.open_now(&file);
        }
        if self.files.asking.is_some() || self.files.updating.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.files.holding.is_empty() {
            return;
        }
        let syncing = self.syncing.as_ref().map(|s| s.account.clone());
        let syncs = |id: &str| syncing.as_deref() == Some(id);
        for (account, path) in self.files.holding.closed(Instant::now(), syncs) {
            self.engine.send(Command::ReleaseFile { account, path });
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// Asks from time to time which files other people have open in the
    /// folder that the view shows.
    fn look_at_open_files(&mut self, a: &Account, path: &str, ctx: &egui::Context) {
        if a.provider != "deskwork" || !path.contains('@') {
            return;
        }
        if self.files.looked_at.is_none_or(|at| at.elapsed() >= LOOK) {
            self.files.looked_at = Some(Instant::now());
            self.engine.send(Command::LookOpenFiles {
                account: a.id.clone(),
                path: format!("{path}/."),
            });
        }
        ctx.request_repaint_after(LOOK);
    }

    fn open_placeholder(&mut self, a: &Account, item: &Item) {
        let key = (a.id.clone(), item.path.clone());
        if self.files.opening.insert(key) {
            let file = item.on_disk(a);
            self.engine.send(Command::OpenPlaceholder(file));
        }
    }

    fn act(&mut self, a: &Account, act: Do) {
        let account = a.id.clone();
        match act {
            Do::Go(view) => self.files.go(view),
            Do::Select(path) => self.files.selected = Some(path),
            Do::Open(item) if item.placeholder => self.open_placeholder(a, &item),
            Do::Open(item) if item.folder => self.files.go(View::Folder {
                account,
                path: item.path,
            }),
            Do::Open(item) => {
                let file = item.on_disk(a);
                let path = item.path;
                self.edit(Opening {
                    account,
                    path,
                    file,
                });
            }
            Do::Pin(path) => {
                let pin = format!("{account}\n{path}");
                if !self.files.pins.remove(&pin) {
                    self.files.pins.insert(pin);
                }
            }
            Do::Share(item) => self.engine.send(Command::ShareFile {
                account,
                file: item.on_disk(a),
            }),
            Do::Matter { path, legwork } => self.engine.send(Command::OpenMatter {
                account,
                path,
                legwork,
            }),
            Do::Show(item) => craft::show(&item.on_disk(a)),
            Do::KeepHere(item) => {
                self.engine
                    .send(Command::DownloadFiles(vec![item.on_disk(a)]));
            }
            Do::KeepOnline(item) => {
                self.engine
                    .send(Command::FreeUpFiles(vec![item.on_disk(a)]));
            }
            Do::Dialog(dialog) => {
                self.files.problem = None;
                self.files.dialog = Some(dialog);
            }
            Do::ListBin => {
                self.files.bin = None;
                self.engine.send(Command::ListDeleted(account));
            }
            Do::Restore(files) => {
                // The list comes after the files are back.
                self.engine.send(Command::RestoreDeleted {
                    account: account.clone(),
                    files,
                });
                self.files.bin = None;
                self.files.bin_asked = true;
                self.engine.send(Command::ListDeleted(account));
            }
        }
    }

    /// The change of a dialog. An error stays in the dialog.
    fn confirm(&mut self, a: &Account, dialog: &Dialog) -> Result<(), String> {
        let bad = |e: BadName| match e {
            BadName::Empty => t("Type a name.").to_string(),
            BadName::Character => tf(
                "A name cannot have these characters: {characters}",
                &[("characters", "< > : \" / \\ | ? *")],
            ),
            BadName::Refused => t("This name is not possible. Type a different name.").to_string(),
        };
        let failed = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                t("This name exists already. Type a different name.").to_string()
            }
            _ => e.to_string(),
        };
        match dialog {
            Dialog::New { kind, name } => {
                let Some(View::Folder { path: folder, .. }) = self.files.view.clone() else {
                    return Ok(());
                };
                let name = check_name(name).map_err(bad)?;
                let path = browse::new_document(a, &folder, &name, *kind).map_err(failed)?;
                self.files.selected = Some(path.clone());
                if *kind != NewKind::Folder {
                    // Nobody has a new file open, but soon others can see it.
                    let file = Opening {
                        account: a.id.clone(),
                        file: drivecraft_core::ondemand::disk_path(&a.local_dir, &path),
                        path,
                    };
                    self.open_now(&file);
                    if self.is_shared(&file) {
                        let (account, path) = (file.account, file.path);
                        self.engine.send(Command::HoldFile { account, path });
                    }
                }
            }
            Dialog::Rename { item, name } => {
                let name = check_name(name).map_err(bad)?;
                let name = match item.folder {
                    true => name,
                    false => with_ending(&name, &item.name),
                };
                if name != item.name {
                    let path = browse::rename(a, item, &name).map_err(failed)?;
                    self.files.selected = Some(path);
                }
            }
            Dialog::Busy { file, .. } => {
                self.open_now(file);
                return Ok(());
            }
            Dialog::Delete { item } => {
                self.engine.send(Command::DeleteFiles {
                    account: a.id.clone(),
                    files: vec![item.path.clone()],
                });
                self.files.selected = None;
                self.files.read_again();
                return Ok(());
            }
        }
        self.files.read_again();
        self.sync_account(&a.id);
        Ok(())
    }
}

// ---------------------------------------------------------------- sidebar

/// The places in the sidebar, and under them the state of the sync.
pub fn sidebar(app: &mut App, ui: &mut Ui) {
    let view = app.view();
    let mut go = None;
    let mut item = |ui: &mut Ui, icon: &str, label: &str, to: View, selected: bool| {
        if nav_item(ui, icon, label, selected).clicked() {
            go = Some(to);
        }
    };
    let firm = firm(app).map(|a| a.id.clone());
    let drives = app.files.loaded.as_ref().map(|l| l.drives.clone());
    let drives = drives
        .filter(|d| *d != Drives::default())
        .or_else(|| app.files_drives.clone());
    if drives.is_some() {
        app.files_drives = drives.clone();
    }
    let in_folder = |id: &str, folder: &str| match &view {
        Some(View::Folder { account, path }) => {
            account == id && (path == folder || path.starts_with(&format!("{folder}/")))
        }
        _ => false,
    };
    if let Some(id) = &firm {
        let account = id.clone();
        let drives = drives.unwrap_or_default();
        let folder = |path: String| View::Folder {
            account: id.clone(),
            path,
        };
        let matters = drives
            .firm
            .as_ref()
            .map(|f| format!("{f}/{}", browse::MATTERS));
        let selected = view.as_ref() == Some(&View::Matters { account })
            || matters.is_some_and(|m| in_folder(id, &m));
        let account = id.clone();
        let label = if app.has_projects() {
            t("Projects")
        } else {
            t("Matters")
        };
        item(
            ui,
            icons::BRIEFCASE,
            label,
            View::Matters { account },
            selected,
        );
        let recent = View::Recent {
            account: id.clone(),
        };
        let selected = view.as_ref() == Some(&recent);
        item(ui, icons::CLOCK, t("Recent files"), recent, selected);
        if let Some(firm) = &drives.firm {
            let team = format!("{firm}/{}", browse::TEAM);
            let selected = in_folder(id, &team);
            item(
                ui,
                icons::USERS,
                t("Team documents"),
                folder(team),
                selected,
            );
        }
        for (i, own) in drives.own.iter().enumerate() {
            let label = if i == 0 { t("My documents") } else { own };
            item(
                ui,
                icons::USER,
                label,
                folder(own.clone()),
                in_folder(id, own),
            );
        }
        let bin = View::Bin {
            account: id.clone(),
        };
        let selected = view.as_ref() == Some(&bin);
        item(ui, icons::TRASH, t("Recycle bin"), bin, selected);
    }
    let others: Vec<(String, String)> = app
        .accounts()
        .iter()
        .filter(|a| Some(&a.id) != firm.as_ref() && !a.awaiting_selection)
        .map(|a| (a.id.clone(), a.name.clone()))
        .collect();
    if firm.is_some() && !others.is_empty() {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(
                RichText::new(t("Other storage"))
                    .font(medium(12.0))
                    .color(Tokens::of(ui).text_dim),
            );
        });
        ui.add_space(4.0);
    }
    for (id, name) in others {
        let selected = view.as_ref().is_some_and(|v| v.account() == id);
        let to = View::Folder {
            account: id,
            path: String::new(),
        };
        item(ui, icons::HARD_DRIVE, &name, to, selected);
    }
    if let Some(view) = go {
        app.files.go(view);
    }

    // The state of the sync, and the way to its pages, at the bottom.
    let bottom = bidi::column_layout(ui).with_main_align(Align::Max);
    let height = ui.available_height();
    if height > 100.0 {
        ui.add_space(height - 92.0);
    }
    ui.with_layout(bottom, |ui| sync_state(app, ui));
}

fn sync_state(app: &mut App, ui: &mut Ui) {
    let tk = Tokens::of(ui);
    let asks = app.accounts().iter().any(|a| {
        !(a.pending_deletes.is_empty() && a.pending_changes.is_empty() && a.conflicts.is_empty())
    });
    let (icon, color, text) = match app.status() {
        Status::Starting => (icons::REFRESH, tk.icon, t("Starting…")),
        _ if asks => (
            icons::TRIANGLE_ALERT,
            tk.warning,
            t("DriveCraft has a question"),
        ),
        Status::Syncing { .. } => (icons::REFRESH, tk.accent, t("Syncing")),
        Status::Error(_) | Status::SignIn => (
            icons::TRIANGLE_ALERT,
            tk.danger,
            t("The sync does not work"),
        ),
        Status::ChooseFolders => (icons::INFO, tk.warning, t("Choose folders")),
        Status::UpToDate => (icons::CIRCLE_CHECK, tk.success, t("Up to date")),
    };
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(RichText::new(icon).font(icon_font(16.0)).color(color));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(text).font(medium(13.0)).color(tk.text)).truncate());
    });
    ui.add_space(8.0);
    if nav_item(ui, icons::SLIDERS, t("Sync settings"), false).clicked() {
        app.page = Page::Overview;
    }
}

// ---------------------------------------------------------------- page

pub fn page(app: &mut App, ui: &mut Ui) {
    let Some(view) = app.view() else {
        return message(ui, t("Choose the folders for this computer."), None);
    };
    let Some(a) = app.account(view.account()).cloned() else {
        return;
    };
    app.files.load(&a, &view, ui.ctx());
    let mut acts = Vec::new();
    match &view {
        View::Matters { .. } => matters(app, ui, &a, &mut acts),
        View::Bin { .. } => bin(app, ui, &mut acts),
        _ => folder(app, ui, &a, &view, &mut acts),
    }
    dialog(app, ui, &a);
    for act in acts {
        app.act(&a, act);
    }
}

/// The title, with actions, and the search field under it.
fn header(ui: &mut Ui, title: egui::text::LayoutJob, actions: impl FnOnce(&mut Ui)) {
    widgets::text_and_actions(
        ui,
        Align::Center,
        |ui| {
            ui.add(egui::Label::new(title).truncate());
        },
        |ui, ()| actions(ui),
    );
    ui.add_space(12.0);
}

fn title(ui: &Ui, number: &str, text: &str) -> egui::text::LayoutJob {
    let tk = Tokens::of(ui);
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat::simple(semibold(22.0), color);
    if !number.is_empty() {
        job.append(number, 0.0, format(tk.accent_text));
        job.append(" ", 0.0, format(tk.text));
    }
    job.append(text, 0.0, format(tk.text));
    job
}

fn search_field(app: &mut App, ui: &mut Ui, hint: &str) {
    let tk = Tokens::of(ui);
    Frame::new()
        .fill(tk.card)
        .stroke(Stroke::new(1.0, tk.field_border))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(12, 0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(36.0);
                ui.label(
                    RichText::new(icons::SEARCH)
                        .font(icon_font(15.0))
                        .color(tk.text_dim),
                );
                let clear = !app.files.query.is_empty();
                let width = ui.available_width() - if clear { 40.0 } else { 0.0 };
                let field = ui.add_sized(
                    vec2(width, 32.0),
                    egui::TextEdit::singleline(&mut app.files.query)
                        .frame(Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text(hint),
                );
                field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, hint));
                if clear && icon_button(ui, icons::X, t("Clear the search")).clicked() {
                    app.files.query.clear();
                }
            });
        });
    ui.add_space(14.0);
}

/// A text in the middle of the page, with one action.
fn message(ui: &mut Ui, text: &str, action: Option<&str>) {
    let _ = message_action(ui, text, action);
}

fn message_action(ui: &mut Ui, text: &str, action: Option<&str>) -> bool {
    let tk = Tokens::of(ui);
    let mut clicked = false;
    card(ui, |ui| {
        ui.label(RichText::new(text).font(regular(13.5)).color(tk.text_dim));
        if let Some(action) = action {
            ui.add_space(8.0);
            clicked = secondary(ui, true, action).clicked();
        }
    });
    clicked
}

// ---------------------------------------------------------------- matters

fn matters(app: &mut App, ui: &mut Ui, a: &Account, acts: &mut Vec<Do>) {
    let projects = app.has_projects();
    let (name, hint) = if projects {
        (t("Projects"), t("Find a project or file"))
    } else {
        (t("Matters"), t("Find a matter or file"))
    };
    header(ui, title(ui, "", name), |_| {});
    search_field(app, ui, hint);
    let Some(loaded) = app.files.loaded.clone() else {
        return;
    };
    if loaded.drives.firm.is_none() {
        let text = t(
            "The documents of the firm are not on this computer. Switch them on in the folders of \
             this account.",
        );
        if message_action(ui, text, Some(t("Choose folders"))) {
            app.page = Page::Account(a.id.clone());
            app.account_tab = crate::AccountTab::Folders;
        }
        return;
    }
    if loaded.drives.matters_closed {
        // A closed folder is one placeholder: this only makes its list.
        let path = format!(
            "{}/{}",
            loaded.drives.firm.unwrap_or_default(),
            browse::MATTERS
        );
        app.open_placeholder(a, &closed_folder(&path));
        return message(ui, t("DriveCraft gets the list…"), None);
    }
    let words = app.files.query.to_lowercase();
    let words: Vec<&str> = words.split_whitespace().collect();
    let fits = |m: &&Matter| {
        let name = m.item.name.to_lowercase();
        words.iter().all(|w| name.contains(w))
    };
    let shown: Vec<&Matter> = loaded.matters.iter().filter(fits).collect();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let pinned: Vec<&Matter> = shown
            .iter()
            .copied()
            .filter(|m| app.files.is_pinned(&a.id, &m.item.path))
            .collect();
        if !pinned.is_empty() && words.is_empty() {
            pinned_cards(ui, &pinned, acts);
            ui.add_space(18.0);
            let all = if projects {
                t("All projects")
            } else {
                t("All matters")
            };
            heading(ui, all);
        }
        if shown.is_empty() && loaded.items.is_empty() {
            message(ui, t("Nothing found."), None);
        }
        if !shown.is_empty() {
            widgets::list_card(ui, |ui| {
                for m in &shown {
                    let pinned = app.files.is_pinned(&a.id, &m.item.path);
                    matter_row(ui, m, pinned, acts);
                }
            });
        }
        if !loaded.items.is_empty() {
            ui.add_space(18.0);
            heading(ui, t("Files"));
            widgets::list_card(ui, |ui| {
                for item in &loaded.items {
                    let who = app.files.who(&item.path);
                    let who = who.first().map(String::as_str);
                    let label = matter_label(&item.path);
                    let row = file_row(ui, item, Some(&label), false, false, who);
                    if row.clicked() {
                        acts.push(Do::Go(View::Folder {
                            account: a.id.clone(),
                            path: parent(&item.path).to_string(),
                        }));
                        acts.push(Do::Select(item.path.clone()));
                    }
                }
            });
        }
        ui.add_space(10.0);
        let tk = Tokens::of(ui);
        let note = match words.is_empty() {
            true => {
                t("Restricted matters keep their files in Paperwork, so they do not show here.")
            }
            false => t(
                "DriveCraft finds names, and only in the folders that you opened. To search in the \
                 content of all documents, use the search in Deskwork.",
            ),
        };
        ui.label(RichText::new(note).font(regular(12.5)).color(tk.text_dim));
    });
}

fn closed_folder(path: &str) -> Item {
    Item {
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        path: path.to_string(),
        folder: true,
        size: None,
        modified: None,
        place: Place::Online,
        placeholder: true,
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let tk = Tokens::of(ui);
    ui.label(RichText::new(text).font(semibold(14.0)).color(tk.text));
    ui.add_space(6.0);
}

fn pinned_cards(ui: &mut Ui, pinned: &[&Matter], acts: &mut Vec<Do>) {
    let tk = Tokens::of(ui);
    const GAP: f32 = 12.0;
    let columns = ((ui.available_width() + GAP) / (200.0 + GAP))
        .floor()
        .max(1.0);
    let width = (ui.available_width() - GAP * (columns - 1.0)) / columns;
    for row in pinned.chunks(columns as usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for m in row {
                let (rect, card) = ui.allocate_exact_size(vec2(width, 84.0), Sense::click());
                card.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, &m.item.name)
                });
                let fill = if card.hovered() { tk.hover } else { tk.card };
                let border = Stroke::new(1.0, tk.card_border);
                let corner = CornerRadius::same(RADIUS_LG);
                ui.painter().rect_filled(rect, corner, fill);
                ui.painter()
                    .rect_stroke(rect, corner, border, egui::StrokeKind::Inside);
                let e = Edges::new(ui, rect.shrink(16.0));
                let (first, second) = match m.number.is_empty() {
                    true => (m.title.as_str(), ""),
                    false => (m.number.as_str(), m.title.as_str()),
                };
                let y = rect.top();
                line(
                    ui,
                    &e,
                    y + 20.0,
                    first,
                    semibold(13.5),
                    tk.accent_text,
                    24.0,
                );
                line(ui, &e, y + 41.0, second, medium(13.5), tk.text, 0.0);
                line(
                    ui,
                    &e,
                    y + 63.0,
                    &short_time(m.item.modified),
                    regular(12.0),
                    tk.text_dim,
                    0.0,
                );
                if card.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    acts.push(Do::Open(m.item.clone()));
                }
                // The pin is a button of its own, on the card.
                let at = pos2(e.end(8.0), y + 20.0);
                let pin = egui::Rect::from_center_size(at, vec2(26.0, 26.0));
                let pin = ui.interact(pin, Id::unique(("pin", &m.item.path)), Sense::click());
                pin_icon(ui, &pin, true);
                if pin.clicked() {
                    acts.push(Do::Pin(m.item.path.clone()));
                }
            }
        });
        ui.add_space(GAP);
    }
}

fn pin_icon(ui: &Ui, pin: &egui::Response, pinned: bool) {
    let tk = Tokens::of(ui);
    let label = if pinned { t("Unpin") } else { t("Pin") };
    pin.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let color = match (pinned, pin.hovered()) {
        (true, _) => tk.accent,
        (false, true) => tk.icon,
        (false, false) => tk.text_faint,
    };
    ui.painter().text(
        pin.rect.center(),
        egui::Align2::CENTER_CENTER,
        icons::PIN,
        icon_font(14.0),
        color,
    );
    pin.clone().on_hover_text(label);
}

/// One line of text from the start edge of `e`, cut at the end edge.
fn line(ui: &Ui, e: &Edges, y: f32, text: &str, font: egui::FontId, color: Color32, less: f32) {
    let width = (e.start(0.0) - e.end(0.0)).abs() - less;
    cell(ui, e, (0.0, width), y, text, font, color);
}

/// A text at `at` = (distance from the start edge, width), cut at its width.
fn cell(
    ui: &Ui,
    e: &Edges,
    at: (f32, f32),
    y: f32,
    text: &str,
    font: egui::FontId,
    color: Color32,
) {
    let mut job = widgets::mixed(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(at.1.max(0.0));
    let galley = ui.painter().layout_job(job);
    let x = e.left_of(e.start(at.0), galley.size().x);
    let top = pos2(x, y - galley.size().y / 2.0);
    ui.painter().galley(top, galley, color);
}

fn row_background(ui: &Ui, row: &egui::Response, selected: bool) {
    let tk = Tokens::of(ui);
    let fill = if selected {
        tk.accent_soft
    } else if row.hovered() {
        tk.hover
    } else {
        return;
    };
    ui.painter()
        .rect_filled(row.rect, CornerRadius::same(RADIUS), fill);
}

fn matter_row(ui: &mut Ui, m: &Matter, pinned: bool, acts: &mut Vec<Do>) {
    let tk = Tokens::of(ui);
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &m.item.name));
    row_background(ui, &row, false);
    let e = Edges::new(ui, rect);
    let y = rect.center().y;
    let width = rect.width();
    cell(
        ui,
        &e,
        (44.0, 76.0),
        y,
        &m.number,
        semibold(13.0),
        tk.accent_text,
    );
    let title = (124.0, width - 124.0 - 232.0);
    cell(ui, &e, title, y, &m.title, medium(13.5), tk.text);
    let time = short_time(m.item.modified);
    cell(
        ui,
        &e,
        (width - 220.0, 92.0),
        y,
        &time,
        regular(12.5),
        tk.text_dim,
    );
    let place = match m.item.place {
        Place::Here | Place::ToSend => t("Here"),
        Place::Some => t("Some here"),
        Place::Online => t("Online"),
        Place::Empty => "",
    };
    cell(
        ui,
        &e,
        (width - 120.0, 112.0),
        y,
        place,
        regular(12.5),
        tk.text_dim,
    );
    let row = row.on_hover_cursor(CursorIcon::PointingHand);
    let pin = egui::Rect::from_center_size(pos2(e.start(22.0), y), vec2(28.0, 28.0));
    let pin = ui.interact(pin, Id::unique(("pin-row", &m.item.path)), Sense::click());
    pin_icon(ui, &pin, pinned);
    if pin.clicked() {
        acts.push(Do::Pin(m.item.path.clone()));
    } else if row.clicked() {
        acts.push(Do::Open(m.item.clone()));
    }
}

/// "M-1042 Harper" for a file in the folder of a matter, else its folder.
fn matter_label(path: &str) -> String {
    match deskwork::matter_of(path) {
        Some(_) => path.split('/').nth(2).unwrap_or_default().to_string(),
        None => parent(path).rsplit('/').next().unwrap_or("").to_string(),
    }
}

// ---------------------------------------------------------------- folder

fn folder(app: &mut App, ui: &mut Ui, a: &Account, view: &View, acts: &mut Vec<Do>) {
    let path = match view {
        View::Folder { path, .. } => path.clone(),
        _ => String::new(),
    };
    app.look_at_open_files(a, &path, ui.ctx());
    let is_recent = matches!(view, View::Recent { .. });
    let matter = deskwork::matter_of(&path).filter(|_| a.provider == "deskwork");
    // The way back.
    if let Some((label, to)) = way_back(app, a, view, &path) {
        let back = if bidi::rtl(ui) {
            icons::CHEVRON_RIGHT
        } else {
            icons::CHEVRON_LEFT
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tk = Tokens::of(ui);
            ui.label(
                RichText::new(back)
                    .font(icon_font(13.0))
                    .color(tk.accent_text),
            );
            if widgets::link(ui, &label).clicked() {
                acts.push(Do::Go(to));
            }
        });
        ui.add_space(4.0);
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    let (number, text) = match view {
        View::Recent { .. } => ("", t("Recent files").to_string()),
        _ if path.is_empty() => ("", a.name.clone()),
        _ => match browse::matter_name(name) {
            (number, title) if matter.is_some() && !title.is_empty() => (number, title.into()),
            _ if path.ends_with(&format!("/{}", browse::TEAM))
                && !path[..path.len() - 5].contains('/') =>
            {
                ("", t("Team documents").into())
            }
            _ if a.provider == "deskwork" && !path.contains('/') => ("", t("My documents").into()),
            _ => ("", name.to_string()),
        },
    };
    let can_make = !is_recent
        && (a.provider != "deskwork" || path.contains('@'))
        && app.files.loaded.as_ref().is_some_and(|l| !l.failed);
    header(ui, title(ui, number, &text), |ui| {
        if matter.is_some() {
            let label = if app.has_projects() {
                t("Open the project")
            } else {
                t("Open the matter")
            };
            if secondary(ui, true, &format!("{}  {label}", icons::EXTERNAL_LINK)).clicked() {
                acts.push(Do::Matter {
                    path: path.clone(),
                    legwork: false,
                });
            }
        }
        if can_make {
            let button = secondary(ui, true, &format!("{}  {}", icons::PLUS, t("New")));
            egui::Popup::menu(&button).show(|ui| {
                for (kind, icon, label) in [
                    (NewKind::Document, icons::FILE_TEXT, t("New document")),
                    (
                        NewKind::Spreadsheet,
                        icons::FILE_SPREADSHEET,
                        t("New spreadsheet"),
                    ),
                    (NewKind::Folder, icons::FOLDER_PLUS, t("New folder")),
                ] {
                    if menu_item(ui, icon, label) {
                        let name = label.to_string();
                        acts.push(Do::Dialog(Dialog::New { kind, name }));
                    }
                }
            });
        }
    });
    search_field(app, ui, t("Find a file"));
    let Some(loaded) = app.files.loaded.clone() else {
        return;
    };
    if loaded.failed {
        return message(
            ui,
            t(
                "This folder is not on this computer. It is possible that a person moved or deleted it.",
            ),
            None,
        );
    }
    let searches = !app.files.query.trim().is_empty();
    if loaded.items.is_empty() {
        let text = if searches {
            t("Nothing found.")
        } else {
            t("This folder has no files.")
        };
        return message(ui, text, None);
    }
    let selected = app.files.selected.clone();
    let selected = loaded
        .items
        .iter()
        .find(|i| Some(&i.path) == selected.as_ref())
        .cloned();
    let syncing = matches!(app.account_status(&a.id), Status::Syncing { .. });
    let elsewhere = is_recent || searches;
    let list = |ui: &mut Ui, acts: &mut Vec<Do>| {
        widgets::list_card(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, true]).show_rows(
                ui,
                ROW,
                loaded.items.len(),
                |ui, rows| {
                    for item in &loaded.items[rows] {
                        let is_selected = selected.as_ref().is_some_and(|s| s.path == item.path);
                        let label = elsewhere.then(|| matter_label(&item.path));
                        let who = app.files.who(&item.path);
                        let who = who.first().map(String::as_str);
                        let row = file_row(ui, item, label.as_deref(), is_selected, syncing, who);
                        if row.double_clicked() {
                            acts.push(Do::Open(item.clone()));
                        } else if row.clicked() || row.secondary_clicked() {
                            acts.push(Do::Select(item.path.clone()));
                        }
                        row.context_menu(|ui| {
                            if menu_item(ui, icons::FOLDER_OPEN, &open_label(item)) {
                                acts.push(Do::Open(item.clone()));
                            }
                            for (icon, label, act) in actions(a, item) {
                                if menu_item(ui, icon, &label) {
                                    acts.push(act);
                                }
                            }
                        });
                    }
                },
            );
        });
    };
    if ui.available_width() < WIDE {
        // The actions under the list.
        if let Some(item) = &selected {
            egui::Panel::bottom("file-actions")
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin {
                    top: 12,
                    ..Margin::ZERO
                }))
                .show(ui, |ui| {
                    bidi::page(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if primary(ui, true, &open_label(item)).clicked() {
                                acts.push(Do::Open(item.clone()));
                            }
                            for (icon, label, act) in actions(a, item) {
                                if secondary(ui, true, &format!("{icon}  {label}")).clicked() {
                                    acts.push(act);
                                }
                            }
                        });
                    });
                });
        }
        return list(ui, acts);
    }
    bidi::end_panel("file-details", ui)
        .exact_size(DETAILS)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new())
        .show(ui, |ui| {
            let who = selected.as_ref().map(|i| app.files.who(&i.path));
            let who = who.unwrap_or_default();
            bidi::page(ui, |ui| details(ui, a, selected.as_ref(), &who, acts));
        });
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(match bidi::rtl(ui) {
            true => Margin {
                left: 16,
                ..Margin::ZERO
            },
            false => Margin {
                right: 16,
                ..Margin::ZERO
            },
        }))
        .show(ui, |ui| bidi::page(ui, |ui| list(ui, acts)));
}

fn way_back(app: &App, a: &Account, view: &View, path: &str) -> Option<(String, View)> {
    let View::Folder { account, .. } = view else {
        return None;
    };
    let up = parent(path);
    let folder = |path: &str| View::Folder {
        account: account.clone(),
        path: path.to_string(),
    };
    if a.provider != "deskwork" {
        let name = match up {
            "" if path.is_empty() => return None,
            "" => a.name.clone(),
            up => up.rsplit('/').next().unwrap_or(up).to_string(),
        };
        return Some((name, folder(up)));
    }
    // The drives have their own places in the sidebar.
    match path.split('/').count() {
        1 => None,
        2 if path.ends_with(browse::TEAM) || path.ends_with(browse::MATTERS) => None,
        3 if up.ends_with(&format!("/{}", browse::MATTERS)) => {
            let account = account.clone();
            let all = if app.has_projects() {
                t("All projects")
            } else {
                t("All matters")
            };
            Some((all.to_string(), View::Matters { account }))
        }
        _ => {
            let name = match up.contains('/') {
                true => up.rsplit('/').next().unwrap_or(up),
                false => t("My documents"),
            };
            Some((name.to_string(), folder(up)))
        }
    }
}

fn menu_item(ui: &mut Ui, icon: &str, label: &str) -> bool {
    let tk = Tokens::of(ui);
    let text = widgets::mixed(&format!("{icon}  {label}"), regular(13.0), tk.text);
    let item = ui.add(egui::Button::new(text).min_size(vec2(190.0, 30.0)));
    if item.clicked() {
        ui.close();
    }
    item.clicked()
}

fn kind_icon(item: &Item) -> &'static str {
    if item.folder {
        return icons::FOLDER;
    }
    match craft::editor(&item.name) {
        Some("GridCraft") => icons::FILE_SPREADSHEET,
        Some(_) => icons::FILE_TEXT,
        None => icons::FILE,
    }
}

/// The icon, the color, and the words for the place of a file.
fn place(tk: &Tokens, item: &Item, syncing: bool) -> (&'static str, Color32, &'static str) {
    match item.place {
        Place::Here => (icons::CIRCLE_CHECK, tk.success, t("Here")),
        Place::Online => (icons::CLOUD, tk.text_dim, t("Online")),
        Place::ToSend if syncing => (icons::REFRESH, tk.accent, t("Sending")),
        Place::ToSend => (icons::REFRESH, tk.accent, t("To send")),
        Place::Some => (icons::CLOUD_CHECK, tk.text_dim, t("Some here")),
        Place::Empty => ("", tk.text_dim, ""),
    }
}

fn file_row(
    ui: &mut Ui,
    item: &Item,
    folder: Option<&str>,
    selected: bool,
    syncing: bool,
    who: Option<&str>,
) -> egui::Response {
    let tk = Tokens::of(ui);
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let (state_icon, state_color, state) = match who {
        Some(who) => (icons::USER, tk.warning, who),
        None => place(tk, item, syncing),
    };
    row.widget_info(|| {
        let label = match who {
            Some(who) => format!("{}, {}", item.name, has_open(who)),
            None => format!("{}, {state}", item.name),
        };
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
    });
    row_background(ui, &row, selected);
    let e = Edges::new(ui, rect);
    let (y, width) = (rect.center().y, rect.width());
    let icon_color = match item.folder || selected {
        true => tk.accent,
        false => tk.icon,
    };
    cell(
        ui,
        &e,
        (14.0, 20.0),
        y,
        kind_icon(item),
        icon_font(17.0),
        icon_color,
    );
    let color = if selected { tk.accent_text } else { tk.text };
    let name = (42.0, width - 42.0 - 214.0);
    match folder {
        None => cell(ui, &e, name, y, &item.name, medium(13.5), color),
        Some(folder) => {
            cell(ui, &e, name, y - 8.0, &item.name, medium(13.0), color);
            cell(ui, &e, name, y + 9.0, folder, regular(11.5), tk.text_dim);
        }
    }
    let time = short_time(item.modified);
    cell(
        ui,
        &e,
        (width - 202.0, 92.0),
        y,
        &time,
        regular(12.5),
        tk.text_dim,
    );
    cell(
        ui,
        &e,
        (width - 104.0, 18.0),
        y,
        state_icon,
        icon_font(14.0),
        state_color,
    );
    cell(
        ui,
        &e,
        (width - 84.0, 80.0),
        y,
        state,
        regular(12.5),
        tk.text_dim,
    );
    row
}

fn has_open(who: &str) -> String {
    tf("{name} has this open", &[("name", who)])
}

fn open_label(item: &Item) -> String {
    match craft::editor(&item.name) {
        Some(app) if !item.folder && craft::installed(app).is_some() => {
            tf("Edit in {app}", &[("app", app)])
        }
        _ => t("Open").to_string(),
    }
}

/// What the user can do with a file or folder, after "Open".
fn actions(a: &Account, item: &Item) -> Vec<(&'static str, String, Do)> {
    let mut list = Vec::new();
    let mut add = |icon, label: &str, act| list.push((icon, label.to_string(), act));
    let in_matter = a.provider == "deskwork" && deskwork::matter_of(&item.path).is_some();
    if in_matter && !item.folder {
        add(
            icons::SEND,
            t("Share with the client"),
            Do::Share(item.clone()),
        );
        add(
            icons::MESSAGE,
            t("Ask Legwork about it"),
            Do::Matter {
                path: item.path.clone(),
                legwork: true,
            },
        );
    }
    let name = match (item.folder, item.name.rfind('.')) {
        (false, Some(i)) if i > 0 => item.name[..i].to_string(),
        _ => item.name.clone(),
    };
    let rename = Dialog::Rename {
        item: item.clone(),
        name,
    };
    // The name of a drive, and the folders that the hub makes, stay.
    let fixed = a.provider == "deskwork"
        && (item.path.split('/').count() <= 2 || {
            let up = parent(&item.path);
            item.folder && up.ends_with(&format!("/{}", browse::MATTERS))
        })
        && item.folder;
    if !fixed {
        add(icons::PENCIL, t("Rename"), Do::Dialog(rename));
    }
    let show = tf(
        "Show in {file_manager}",
        &[("file_manager", crate::file_manager_name())],
    );
    add(icons::FOLDER_OPEN, &show, Do::Show(item.clone()));
    if !item.folder && a.is_on_demand_file(&item.path) {
        match item.placeholder {
            true => add(
                icons::DOWNLOAD,
                t("Keep on this computer"),
                Do::KeepHere(item.clone()),
            ),
            false => add(
                icons::CLOUD,
                t("Keep only online"),
                Do::KeepOnline(item.clone()),
            ),
        }
    }
    if !item.folder {
        let item = item.clone();
        add(
            icons::TRASH,
            t("Delete"),
            Do::Dialog(Dialog::Delete { item }),
        );
    }
    list
}

fn details(ui: &mut Ui, a: &Account, item: Option<&Item>, who: &[String], acts: &mut Vec<Do>) {
    let tk = Tokens::of(ui);
    let Some(item) = item else {
        ui.label(
            RichText::new(t("Select a file to see what you can do with it."))
                .font(regular(12.5))
                .color(tk.text_dim),
        );
        return;
    };
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 96.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS), tk.field);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        kind_icon(item),
        icon_font(38.0),
        tk.accent,
    );
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    let name = RichText::new(&item.name)
        .font(semibold(14.5))
        .color(tk.text);
    ui.add(egui::Label::new(name).wrap());
    let mut about: Vec<String> = Vec::new();
    about.extend(item.size.map(i18n::bytes));
    about.extend(item.modified.map(|_| short_time(item.modified)));
    let place = match item.place {
        Place::Here => t("On this computer and online"),
        Place::Online if item.folder => t("Online"),
        Place::Online => t("Only online. It downloads when you open it."),
        Place::ToSend => t("Your last change is not online yet."),
        Place::Some => t("Some here"),
        Place::Empty => "",
    };
    about.push(place.to_string());
    for text in about.iter().filter(|text| !text.is_empty()) {
        ui.label(RichText::new(text).font(regular(12.5)).color(tk.text_dim));
    }
    for who in who {
        let text = RichText::new(has_open(who)).font(medium(12.5));
        ui.add(egui::Label::new(text.color(tk.warning)).wrap());
    }
    ui.add_space(8.0);
    let open = open_label(item);
    let button = egui::Button::new(widgets::mixed(&open, medium(13.0), tk.primary_text))
        .fill(tk.primary_bg)
        .corner_radius(CornerRadius::same(RADIUS));
    if ui
        .add_sized(vec2(width, 36.0), button)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
    {
        acts.push(Do::Open(item.clone()));
    }
    ui.add_space(6.0);
    for (icon, label, act) in actions(a, item) {
        if nav_item(ui, icon, &label, false).clicked() {
            acts.push(act);
        }
    }
}

// ---------------------------------------------------------------- recycle bin

fn bin(app: &mut App, ui: &mut Ui, acts: &mut Vec<Do>) {
    let tk = Tokens::of(ui);
    header(ui, title(ui, "", t("Recycle bin")), |ui| {
        if icon_button(ui, icons::REFRESH, t("Refresh")).clicked() {
            app.files.bin = None;
        }
    });
    let deleted = match &app.files.bin {
        None => {
            if !app.files.bin_asked {
                app.files.bin_asked = true;
                acts.push(Do::ListBin);
            }
            return message(ui, t("DriveCraft gets the list…"), None);
        }
        Some(Err(e)) => return message(ui, e, None),
        Some(Ok(deleted)) => deleted.clone(),
    };
    app.files.bin_asked = false;
    ui.label(
        RichText::new(t(
            "The files that you or your colleagues deleted. The bin of the firm is for all people \
             of the firm, and the bin of your documents is only for you.",
        ))
        .font(regular(12.5))
        .color(tk.text_dim),
    );
    ui.add_space(12.0);
    if deleted.is_empty() {
        return message(ui, t("The recycle bin is empty."), None);
    }
    widgets::list_card(ui, |ui| {
        ScrollArea::vertical().auto_shrink([false, true]).show_rows(
            ui,
            56.0,
            deleted.len(),
            |ui, rows| {
                for file in &deleted[rows] {
                    bin_row(ui, file, acts);
                }
            },
        );
    });
}

fn bin_row(ui: &mut Ui, file: &Deleted, acts: &mut Vec<Do>) {
    let tk = Tokens::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let e = Edges::new(ui, rect);
    let (y, width) = (rect.center().y, rect.width());
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let text = (14.0, width - 14.0 - 262.0);
    cell(ui, &e, text, y - 9.0, name, medium(13.5), tk.text);
    // Without the drive: "Matters/M-1042 Harper".
    let folder = recycle::split_drive(parent(&file.path)).1;
    cell(ui, &e, text, y + 10.0, folder, regular(12.0), tk.text_dim);
    let who = (width - 250.0, 130.0);
    let by = tf("Deleted by {name}", &[("name", &file.by)]);
    cell(ui, &e, who, y - 9.0, &by, regular(12.5), tk.text_dim);
    let when = short_time(Some(file.deleted));
    cell(ui, &e, who, y + 10.0, &when, regular(12.5), tk.text_dim);
    let button = e.span(e.end(116.0), e.end(8.0)).shrink2(vec2(0.0, 12.0));
    let layout = bidi::end_layout(ui, Align::Center);
    let builder = egui::UiBuilder::new().max_rect(button).layout(layout);
    let mut child = ui.new_child(builder.id_salt(&file.in_bin));
    if secondary(&mut child, true, t("Restore")).clicked() {
        acts.push(Do::Restore(vec![file.in_bin.clone()]));
    }
}

// ---------------------------------------------------------------- dialogs

fn dialog(app: &mut App, ui: &mut Ui, a: &Account) {
    let Some(mut dialog) = app.files.dialog.clone() else {
        return;
    };
    let tk = Tokens::of(ui);
    let (mut yes, mut close, mut read) = (false, false, false);
    let frame = Frame::new()
        .fill(tk.card)
        .stroke(Stroke::new(1.0, tk.card_border))
        .corner_radius(CornerRadius::same(RADIUS_LG))
        .inner_margin(Margin::same(24));
    let problem = app.files.problem.clone();
    let modal = egui::Modal::new(Id::unique("files-dialog"))
        .frame(frame)
        .show(ui.ctx(), |ui| {
            bidi::page(ui, |ui| {
                ui.set_width(400.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                let (title, ok) = match &dialog {
                    Dialog::New { kind, .. } => (
                        match kind {
                            NewKind::Document => t("New document"),
                            NewKind::Spreadsheet => t("New spreadsheet"),
                            NewKind::Folder => t("New folder"),
                        },
                        t("Create"),
                    ),
                    Dialog::Rename { .. } => (t("Rename"), t("Rename")),
                    Dialog::Delete { .. } => (t("Delete this file?"), t("Delete")),
                    Dialog::Busy { .. } => (t("This file is open"), t("Edit anyway")),
                };
                let label = RichText::new(title).font(semibold(18.0)).color(tk.text);
                let label = ui.label(label).id;
                match &mut dialog {
                    Dialog::New { name, .. } | Dialog::Rename { name, .. } => {
                        let field = ui
                            .add_sized(
                                vec2(400.0, 34.0),
                                egui::TextEdit::singleline(name).align(egui::Align2::LEFT_CENTER),
                            )
                            .labelled_by(label);
                        if ui.memory(|m| m.focused().is_none()) && !field.lost_focus() {
                            field.request_focus();
                        }
                        yes = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    }
                    Dialog::Delete { item } => {
                        let text = delete_text(a, item);
                        ui.label(RichText::new(text).font(regular(13.0)).color(tk.text_dim));
                    }
                    Dialog::Busy { file, who } => {
                        let name = file.path.rsplit('/').next().unwrap_or_default();
                        ui.label(RichText::new(name).font(medium(13.0)).color(tk.text));
                        for who in who {
                            let text = RichText::new(has_open(who)).font(medium(13.0));
                            ui.label(text.color(tk.warning));
                        }
                        let text = t("If two people save a file, DriveCraft keeps both versions as two files.");
                        ui.label(RichText::new(text).font(regular(13.0)).color(tk.text_dim));
                    }
                }
                if let Some(problem) = &problem {
                    ui.label(RichText::new(problem).font(regular(12.5)).color(tk.danger));
                }
                ui.add_space(8.0);
                ui.with_layout(bidi::end_layout(ui, Align::Center), |ui| {
                    // The safe answer comes first.
                    if matches!(dialog, Dialog::Busy { .. }) {
                        read = primary(ui, true, t("Open a copy to read")).clicked();
                    }
                    yes |= match &dialog {
                        Dialog::Delete { .. } => danger(ui, true, ok).clicked(),
                        Dialog::Busy { .. } => secondary(ui, true, ok).clicked(),
                        _ => primary(ui, true, ok).clicked(),
                    };
                    close = secondary(ui, true, t("Cancel")).clicked();
                });
            })
        });
    if yes {
        match app.confirm(a, &dialog) {
            Ok(()) => {
                app.files.dialog = None;
                app.files.problem = None;
                return;
            }
            Err(e) => app.files.problem = Some(e),
        }
    }
    if read && let Dialog::Busy { file, .. } = &dialog {
        match open_copy(file) {
            Ok(_copy) => {
                close = true;
                #[cfg(test)]
                app.files.started.push(_copy);
            }
            Err(e) => app.files.problem = Some(e.to_string()),
        }
    }
    close |= modal.should_close();
    if close && let Dialog::Busy { file, .. } = &dialog {
        app.release(file);
    }
    app.files.dialog = (!close).then_some(dialog);
}

fn open_copy(file: &Opening) -> std::io::Result<PathBuf> {
    let name = file.path.rsplit('/').next().unwrap_or_default();
    let (name, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    let name = tf("{name} (copy to read)", &[("name", name)]);
    let copy = browse::copy_to_read(&file.file, &format!("{name}.{ending}"))?;
    craft::open(&copy);
    Ok(copy)
}

fn delete_text(a: &Account, item: &Item) -> String {
    let name = [("file", item.name.as_str())];
    if recycle::recycles(&a.provider) {
        tf(
            "\"{file}\" goes to the recycle bin. You can restore it from there.",
            &name,
        )
    } else {
        tf(
            "DriveCraft deletes \"{file}\" on this computer, and online at the next sync.",
            &name,
        )
    }
}

// ---------------------------------------------------------------- texts

/// The time of a change today, else its date.
fn clock_or_date(time: jiff::Timestamp) -> (bool, String) {
    let time = time.to_zoned_datetime(jiff::tz::TimeZone::system());
    if time.date() == jiff::ZonedDateTime::now().date() {
        (true, time.strftime("%H:%M").to_string())
    } else {
        (false, time.strftime("%Y-%m-%d").to_string())
    }
}

/// "Today 09:41", or the date.
fn short_time(time: Option<jiff::Timestamp>) -> String {
    match time.map(clock_or_date) {
        None => String::new(),
        Some((true, clock)) => tf("Today {time}", &[("time", &clock)]),
        Some((false, date)) => date,
    }
}

#[cfg(test)]
pub mod tests;
