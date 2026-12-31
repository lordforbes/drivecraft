//! NAS drives of Synology and QNAP, through SMB (`SignIn::Share`).
//!
//! SMB is the file sharing protocol that both NAS systems turn on by
//! default (Synology DSM: Control Panel > File Services > SMB; QNAP QTS:
//! Control Panel > Network & File Services > Win/Mac/NFS/WebDAV). rclone's
//! `smb` backend sets modification times (precision 1 ms, tested with rclone
//! v1.76.0 and Samba), so bisync finds the newer version, and
//! `computer_wins` stays false. SMB gives no hashes: bisync compares sizes
//! and modification times.
//!
//! The account syncs one shared folder, or a folder in it
//! (`Account::remote_path` is "share/folder"). SMB has no sign-in session
//! and no device key, so the password stays in the rclone file of
//! DriveCraft (obscured, and the file has mode 600), like the S3 keys. A
//! sign-in again changes only the password (and the port, if the user
//! types one): the server and the shared folder stay, because a different
//! place makes bisync delete the local copies.
//!
//! Both NAS systems keep their own folders in the shared folders: the
//! Recycle Bin (a delete over SMB moves the file there, so a sync of it
//! would bring each deleted file back), snapshots, and thumbnails in each
//! folder. They never sync (`system_folders`).

use crate::i18n::later;

/// The prefixes that the user can type before the server address:
/// `smb://nas`, or `\\nas` as in Windows Explorer.
const SCHEMES: &[&str] = &["smb://", "\\\\", "//"];

/// The default SMB port. rclone uses it when the remote has no `port`.
pub const DEFAULT_PORT: u16 = 445;

/// The host and the port of the server address of a NAS: a name
/// (`ds920.local`), an IPv4 or an IPv6 address, with an optional port
/// (`address::host_port`).
pub fn server(input: &str) -> Option<(String, Option<u16>)> {
    crate::address::host_port(input, SCHEMES)
}

/// The server address and the separate port field of the sign-in form.
pub fn server_with_port(server: &str, port: &str) -> Option<(String, Option<u16>)> {
    crate::address::with_port(server, port, SCHEMES)
}

/// The characters that SMB does not allow in the name of a shared folder.
const NOT_IN_SHARE: &[char] = &[
    '"', '/', '\\', '[', ']', ':', '|', '<', '>', '+', '=', ';', ',', '*', '?',
];

/// The shared folder and an optional folder in it, as `Account::remote_path`:
/// "share" or "share/folder". The user can type `\` as in Windows. None
/// for an empty value, for "." and ".." parts, for control characters, and
/// for `IPC$` (no files).
pub fn share_path(input: &str) -> Option<String> {
    let path = input.trim().replace('\\', "/");
    let path = path.trim_matches('/');
    let mut parts = path.split('/');
    let share = parts.next()?;
    let share_ok = !share.is_empty()
        && share.len() <= 80
        && share.trim() == share
        && !share.eq_ignore_ascii_case("IPC$")
        && !share
            .chars()
            .any(|c| c.is_control() || NOT_IN_SHARE.contains(&c));
    let rest_ok = parts.all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.trim() == part
            && !part.chars().any(|c| c.is_control())
    });
    (share_ok && rest_ok).then(|| path.to_string())
}

/// The user name and the optional domain: "user", or "DOMAIN\user" for a
/// NAS in a Windows domain. Without a domain, rclone uses `WORKGROUP`,
/// which is right for the local users of a NAS. None for an empty name.
pub fn user(input: &str) -> Option<(String, Option<String>)> {
    let input = input.trim();
    let (domain, name) = match input.split_once('\\') {
        Some((domain, name)) => (Some(domain.trim()), name.trim()),
        None => (None, input),
    };
    let ok = |s: &str| {
        !s.is_empty() && s.len() <= 256 && !s.chars().any(|c| c.is_control() || c == '\\')
    };
    if !ok(name) || domain.is_some_and(|d| !ok(d)) {
        return None;
    }
    Some((name.to_string(), domain.map(String::from)))
}

/// The folders that the NAS keeps in its shared folders. They never sync,
/// and the folder list does not show them, at any level. Synology: the
/// Recycle Bin (`#recycle`), the snapshots (`#snapshot`), and the
/// thumbnails and indexes in each folder (`@eaDir`). QNAP: the Network
/// Recycle Bin (`@Recycle`), the snapshots (`@Recently-Snapshot`), and the
/// thumbnails in each folder (`.@__thumb`).
pub fn system_folders(provider: &str) -> &'static [&'static str] {
    match provider {
        "synology" => &["#recycle", "#snapshot", "@eaDir"],
        "qnap" => &["@Recycle", "@Recently-Snapshot", ".@__thumb"],
        _ => &[],
    }
}

/// True for a path with one of the `system_folders` in it, at any level.
pub fn in_system_folder(provider: &str, path: &str) -> bool {
    let system = system_folders(provider);
    !system.is_empty() && path.split('/').any(|part| system.contains(&part))
}

/// True when the NAS refused the user name or the password, for example
/// after a password change: "response error: The attempted logon is
/// invalid. This is either due to a bad username or authentication
/// information." (`STATUS_LOGON_FAILURE`, rclone v1.76.0 with Samba).
pub fn refused(error: &str) -> bool {
    error
        .to_lowercase()
        .contains("the attempted logon is invalid")
}

/// A clear reason for an error of the check at the sign-in, in English
/// (the caller translates it). None for an error that DriveCraft does not
/// know: then the caller shows the error of rclone.
pub fn explain(error: &str) -> Option<&'static str> {
    let e = error.to_lowercase();
    if refused(error) {
        Some(later(
            "the NAS did not accept the user name or the password",
        ))
    } else if e.contains("network name not found") || e.contains("share name cannot be found") {
        Some(later(
            "the shared folder does not exist on the NAS. Type the name of a shared folder, \
             for example home or photo",
        ))
    } else if e.contains("access is denied") || e.contains("access_denied") {
        Some(later(
            "this user has no permission to read the shared folder",
        ))
    } else if e.contains("connection refused") || e.contains("i/o timeout") {
        Some(later(
            "no connection to the NAS. Check the address and the port, and that SMB is on \
             in the settings of the NAS",
        ))
    } else if e.contains("no such host") {
        Some(later("the NAS was not found. Check the server address"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nas_addresses_are_checked() {
        for (input, host, port) in [
            ("ds920.local", "ds920.local", None),
            ("\\\\DS920", "ds920", None),
            ("smb://192.168.1.20:4450", "192.168.1.20", Some(4450)),
            ("//nas", "nas", None),
            ("[fd00::20]:445", "fd00::20", Some(445)),
        ] {
            assert_eq!(server(input), Some((host.to_string(), port)), "{input}");
        }
        for input in ["", "\\\\nas\\share", "smb://nas/share", "nas:0", "-x"] {
            assert_eq!(server(input), None, "{input}");
        }
        assert_eq!(
            server_with_port("nas", "4450"),
            Some(("nas".into(), Some(4450)))
        );
        assert_eq!(server_with_port("nas:445", "4450"), None);
    }

    #[test]
    fn shared_folders_are_checked() {
        for (input, wanted) in [
            ("home", "home"),
            (" photo/2024 ", "photo/2024"),
            ("/Public/Team/", "Public/Team"),
            ("\\Multimedia\\Music", "Multimedia/Music"),
            ("backup$", "backup$"),
        ] {
            assert_eq!(share_path(input).as_deref(), Some(wanted), "{input}");
        }
        for input in [
            "", "/", " ", "IPC$", "ipc$/x", "a//b", "a/../b", "a/./b", "sha:re", "sha*re", "a\nb",
            "share/ x",
        ] {
            assert_eq!(share_path(input), None, "{input:?}");
        }
    }

    #[test]
    fn domain_users_are_split() {
        assert_eq!(user(" chris "), Some(("chris".into(), None)));
        assert_eq!(
            user("CFUK\\chris"),
            Some(("chris".into(), Some("CFUK".into())))
        );
        assert_eq!(user(""), None);
        assert_eq!(user("CFUK\\"), None);
        assert_eq!(user("\\chris"), None);
        assert_eq!(user("a\\b\\c"), None);
    }

    #[test]
    fn nas_errors_are_explained() {
        let logon = "couldn't connect SMB: response error: The attempted logon is invalid. \
                     This is either due to a bad username or authentication information.";
        assert!(refused(logon));
        assert!(explain(logon).unwrap().contains("password"));
        let share = "couldn't initialize SMB: response error: {Network Name Not Found} The \
                     specified share name cannot be found on the remote server.";
        assert!(explain(share).unwrap().contains("shared folder"));
        let port = "couldn't connect SMB: dial tcp 127.0.0.1:4451: connect: connection refused";
        assert!(explain(port).unwrap().contains("port"));
        assert!(explain("dial tcp: lookup nas.invalid: no such host").is_some());
        assert_eq!(explain("something else"), None);
        assert!(!refused(port));
    }

    #[test]
    fn only_nas_providers_have_system_folders() {
        assert!(system_folders("synology").contains(&"#recycle"));
        assert!(system_folders("qnap").contains(&"@Recycle"));
        assert!(system_folders("sftp").is_empty());
        assert!(in_system_folder("synology", "Photos/@eaDir/a.jpg"));
        assert!(in_system_folder("qnap", "@Recycle"));
        assert!(!in_system_folder("synology", "Photos/my@eaDir/a.jpg"));
        assert!(!in_system_folder("sftp", "@eaDir/a.jpg"));
    }
}
