//! Starts the Craft app for a file: the default program of the computer can
//! be another one, because the Craft installers do not change it.

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// Opens a file in its Craft app, or without it in the default program.
pub fn open(file: &Path) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let started = editor(&name)
        .and_then(installed)
        .is_some_and(|program| start(&program, file).is_ok());
    if !started {
        crate::open_in_file_manager(file);
    }
}

fn start(program: &Path, file: &Path) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        // `open` uses the app that runs already.
        Command::new("open")
            .arg("-a")
            .arg(program)
            .arg(file)
            .spawn()?;
    } else {
        Command::new(program).arg(file).spawn()?;
    }
    Ok(())
}

/// Shows a file in the file manager, selected where the system can do it.
pub fn show(file: &Path) {
    let folder = file.parent().unwrap_or(file);
    let shown = if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(file).spawn().is_ok()
    } else if cfg!(windows) {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(file);
        Command::new("explorer").arg(select).spawn().is_ok()
    } else {
        false
    };
    if !shown {
        crate::open_in_file_manager(folder);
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

    #[test]
    fn a_program_that_is_not_there_is_not_installed() {
        assert_eq!(installed("NoSuchCraftApp"), None);
    }
}
