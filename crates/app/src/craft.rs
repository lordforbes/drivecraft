//! Starts the Craft app for a file: the default program of the computer can
//! be another one, because the Craft installers do not change it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// The Craft app that edits this kind of file.
pub fn editor(name: &str) -> Option<&'static str> {
    let ending = name.rsplit_once('.')?.1.to_lowercase();
    Some(match ending.as_str() {
        "docx" | "docm" | "dotx" | "dotm" | "odt" | "rtf" => "WordCraft",
        "xlsx" | "xlsm" | "xltx" | "ods" => "GridCraft",
        "pptx" | "potx" | "ppsx" => "DeckCraft",
        "pdf" => "PdfCraft",
        _ => return None,
    })
}

/// Where the installers put an app, or None when it is not there.
pub fn installed(app: &str) -> Option<PathBuf> {
    places(app).into_iter().find(|p| p.exists())
}

#[cfg(target_os = "macos")]
fn places(app: &str) -> Vec<PathBuf> {
    let bundle = format!("{app}.app");
    let home = crate::dirs_home().map(|h| h.join("Applications"));
    let folders = [Some(PathBuf::from("/Applications")), home];
    let folders = folders.into_iter().flatten();
    folders.map(|folder| folder.join(&bundle)).collect()
}

/// The MSI packages install for the computer or for one user.
#[cfg(windows)]
fn places(app: &str) -> Vec<PathBuf> {
    let program = Path::new("ArtCraft")
        .join(app)
        .join(format!("{}.exe", app.to_lowercase()));
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let folders = [
        var("ProgramW6432"),
        var("ProgramFiles"),
        var("LOCALAPPDATA").map(|d| d.join("Programs")),
    ];
    let folders = folders.into_iter().flatten();
    folders.map(|folder| folder.join(&program)).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn places(app: &str) -> Vec<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .map(|folder| folder.join(app.to_lowercase()))
        .collect()
}

/// Opens a file in its Craft app, or without it in the default program. Gives
/// the program to look at: it ends when the user closes the app (`holding`).
pub fn open(file: &Path) -> Option<Child> {
    if cfg!(test) {
        return None; // A test starts no app on the computer.
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let started = editor(&name)
        .and_then(installed)
        .and_then(|program| start(&program, file).ok());
    if started.is_none() {
        crate::open_in_file_manager(file);
    }
    started
}

fn start(program: &Path, file: &Path) -> std::io::Result<Child> {
    if cfg!(target_os = "macos") {
        // `open` uses the app that runs already, and with `-W` it ends with
        // the app.
        Command::new("open")
            .arg("-W")
            .arg("-a")
            .arg(program)
            .arg(file)
            .spawn()
    } else {
        Command::new(program).arg(file).spawn()
    }
}

/// Shows a file in the file manager, selected where the system can do it.
pub fn show(file: &Path) {
    let folder = file.parent().unwrap_or(file);
    let shown = if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(file).spawn().is_ok()
    } else {
        select_in_explorer(file)
    };
    if !shown {
        crate::open_in_file_manager(folder);
    }
}

/// `arg` puts the quotation marks around all of "/select,…", and Explorer
/// does not understand that.
#[cfg(windows)]
fn select_in_explorer(file: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let select = explorer_select(&file.to_string_lossy());
    Command::new("explorer").raw_arg(select).spawn().is_ok()
}

#[cfg(not(windows))]
fn select_in_explorer(_file: &Path) -> bool {
    false
}

/// The argument of Explorer that shows a file in its folder. A path of the
/// Files view has both separators.
#[cfg(any(windows, test))]
fn explorer_select(file: &str) -> String {
    format!("/select,\"{}\"", file.replace('/', "\\"))
}

/// The program that opens a web page in the default browser, and its
/// arguments before the address. Not Explorer: it opens the Documents folder
/// for an address with "?" or "=" in it.
pub fn browser(system: &str) -> (&'static str, &'static [&'static str]) {
    match system {
        "macos" => ("open", &[]),
        "windows" => ("rundll32", &["url.dll,FileProtocolHandler"]),
        _ => ("xdg-open", &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_office_file_has_its_editor() {
        assert_eq!(editor("Lease v2.DOCX"), Some("WordCraft"));
        assert_eq!(editor("Fees.xlsx"), Some("GridCraft"));
        assert_eq!(editor("Brief.pptx"), Some("DeckCraft"));
        assert_eq!(editor("Bundle.pdf"), Some("PdfCraft"));
        for other in ["photo.jpg", "docx", "README", "a.docx.zip"] {
            assert_eq!(editor(other), None, "{other}");
        }
    }

    /// Explorer opens the Documents folder for a web address with "?" or "="
    /// in it, so the Share link of Deskwork never came to the browser
    /// (tested on Windows 11).
    #[test]
    fn windows_does_not_open_a_web_page_with_explorer() {
        let (program, before) = browser("windows");
        assert_eq!(program, "rundll32");
        assert_eq!(before, ["url.dll,FileProtocolHandler"]);
        assert_eq!(browser("macos").0, "open");
        assert_eq!(browser("linux").0, "xdg-open");
    }

    /// Only the path has quotation marks, and each separator is a backslash:
    /// for all other forms, Explorer opens the Documents folder.
    #[test]
    fn explorer_gets_a_path_that_it_can_read() {
        assert_eq!(
            explorer_select(r"C:\DriveCraft\d@x.test/Matters/M-1 A b/Lease 7.docx"),
            r#"/select,"C:\DriveCraft\d@x.test\Matters\M-1 A b\Lease 7.docx""#
        );
    }

    #[test]
    fn a_program_that_is_not_there_is_not_installed() {
        assert_eq!(installed("NoSuchCraftApp"), None);
    }
}
