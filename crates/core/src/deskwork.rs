//! Deskwork (`SignIn::Deskwork`): the file storage of a Deskwork server.
//!
//! Deskwork keeps files in Stalwart, which gives each person a drive over
//! WebDAV at `https://<server>/dav/file/<email>/`, and the drives that the
//! person can reach (the firm's shared drive, a group account) beside it.
//! The account lists `/dav/file/`, so each drive is one top-level folder
//! (named with its email address), and the folder selection picks them.
//! rclone's `webdav` backend with `vendor = owncloud`: with the generic
//! vendor, rclone does not trust the modification times of the server, so
//! bisync compares only sizes and misses a change that keeps the size
//! (tested with Stalwart 1.2.4 and rclone v1.76.1). With `owncloud`, rclone
//! reads the time of each file (precision 1 s), so `computer_wins` stays
//! false. Stalwart keeps its own time of an upload, not the time of this
//! computer, so `Engine::correct_upload_times` gives that time to the local file
//! and to the lists of bisync after each upload (`keeps_own_times`).
//!
//! The person signs in with their email address and an app password of
//! the server. WebDAV has no session, so the app password stays in the
//! rclone file (obscured), like the password of a NAS. A sign-in again
//! changes only the app password: the server and the user stay.

use crate::i18n::later;

/// The part of the WebDAV address after the server.
const FILES: &str = "/dav/file/";

/// The text of Stalwart when it refuses the user or the app password (HTTP
/// 401: "You have to authenticate first."), in lower case.
pub const REFUSED: &str = "you have to authenticate first";

/// True for a provider whose server gives each upload its own time, and not
/// the time of the file on this computer. bisync does not know that: it writes
/// the time of this computer in its list, so at the next sync the file looks
/// changed online too.
pub fn keeps_own_times(provider: &str) -> bool {
    crate::providers::provider(provider)
        .is_some_and(|p| matches!(p.sign_in, crate::providers::SignIn::Deskwork { .. }))
}

/// The address of a Deskwork server, as `https://host[:port]` without a
/// slash at the end: the same rules as a Nextcloud server address, but
/// without a path (the files are always at `/dav/file/`).
pub fn server(input: &str) -> Option<String> {
    let server = crate::nextcloud::server(input)?;
    let after_scheme = server.split_once("://").map_or("", |(_, rest)| rest);
    (!after_scheme.contains('/')).then_some(server)
}

/// The WebDAV address of all the drives of the person, for rclone.
pub fn webdav_url(server: &str) -> String {
    format!("{server}{FILES}")
}

/// The user: an email address, in lower case. None for a value that is not
/// an email address.
pub fn user(input: &str) -> Option<String> {
    let user = input.trim().to_lowercase();
    let (name, domain) = user.split_once('@')?;
    let ok = |s: &str| {
        !s.is_empty()
            && !s
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '@')
    };
    (ok(name) && ok(domain) && domain.contains('.') && user.len() <= 254).then_some(user)
}

/// A clear reason for an error of the check at the sign-in, in English
/// (the caller translates it). None for an error that DriveCraft does not
/// know: then the caller shows the error of rclone.
pub fn explain(error: &str) -> Option<&'static str> {
    let e = error.to_lowercase();
    if e.contains(REFUSED) || e.contains("401 unauthorized") {
        Some(later(
            "the server did not accept the email address or the app password",
        ))
    } else if e.contains("no such host") {
        Some(later("the server was not found. Check the server address"))
    } else if e.contains("connection refused") || e.contains("i/o timeout") {
        Some(later(
            "no connection to the server. Check the server address, and that this computer \
             can reach it (for example through the VPN of the firm)",
        ))
    } else if e.contains("405 method not allowed") || e.contains("404 not found") {
        Some(later(
            "this address has no Deskwork files. Type the address of the Deskwork mail \
             server, for example mail.firm.example",
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses() {
        assert_eq!(
            server(" mail.firm.example "),
            Some("https://mail.firm.example".into())
        );
        assert_eq!(
            server("https://Mail.Firm.Example/"),
            Some("https://mail.firm.example".into())
        );
        assert_eq!(
            server("mail.firm.example:8443"),
            Some("https://mail.firm.example:8443".into())
        );
        assert_eq!(
            server("http://localhost:8080"),
            Some("http://localhost:8080".into())
        );
        assert_eq!(
            server("http://mail.firm.example"),
            None,
            "plain http only for this computer"
        );
        assert_eq!(
            server("https://mail.firm.example/dav/file/"),
            None,
            "no path"
        );
        assert_eq!(server("--config=/etc/x"), None);
        assert_eq!(server(""), None);
    }

    #[test]
    fn the_webdav_address_lists_every_drive() {
        assert_eq!(
            webdav_url("https://mail.firm.example"),
            "https://mail.firm.example/dav/file/"
        );
    }

    #[test]
    fn users_are_email_addresses() {
        assert_eq!(
            user(" S.Patel@Firm.Example "),
            Some("s.patel@firm.example".into())
        );
        assert_eq!(user("s.patel"), None);
        assert_eq!(user("a@b@c"), None);
        assert_eq!(user("sam patel@firm.example"), None);
        assert_eq!(user(""), None);
    }

    #[test]
    fn errors_of_the_server_have_clear_reasons() {
        // rclone v1.76.1 with Stalwart 1.2.4, 16 December 2026.
        let refused = r#"couldn't list files: {"type":"about:blank","status":401,"title":"Unauthorized","detail":"You have to authenticate first."}: 401 Unauthorized"#;
        assert_eq!(
            explain(refused),
            Some("the server did not accept the email address or the app password")
        );
        assert!(explain(r#"couldn't list files: Propfind "https://nosuch.example/dav/file/": dial tcp: lookup nosuch.example: no such host"#).unwrap().starts_with("the server was not found"));
        assert!(
            explain("dial tcp 127.0.0.1:9: connect: connection refused")
                .unwrap()
                .starts_with("no connection to the server")
        );
        assert!(
            explain("</html>: 405 Method Not Allowed")
                .unwrap()
                .starts_with("this address has no Deskwork files")
        );
        assert!(
            explain("404 Not Found")
                .unwrap()
                .starts_with("this address has no Deskwork files")
        );
        assert_eq!(explain("something else"), None);
    }
}
