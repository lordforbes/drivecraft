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

/// The address of the Deskwork hub for a server: the override (a setting,
/// `DRIVECRAFT_DESKWORK_HUB`) when one is given, else `deskwork.` and the
/// domain of the server without its first name (`mail.lab.example` gives
/// `deskwork.lab.example`). Only `https`. None for an address that does not
/// fit.
pub fn hub_for(server: &str, override_: Option<&str>) -> Option<String> {
    if let Some(o) = override_.map(str::trim).filter(|o| !o.is_empty()) {
        let o = o.trim_end_matches('/');
        let host = o.strip_prefix("https://")?;
        return (!host.is_empty() && !host.contains(['/', '?', '#', '@', ' ']))
            .then(|| o.to_lowercase());
    }
    let host = server
        .strip_prefix("https://")?
        .split([':', '/'])
        .next()?
        .to_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return None;
    }
    let domain = if labels.len() >= 3 {
        labels[1..].join(".")
    } else {
        host.clone()
    };
    Some(format!("https://deskwork.{domain}"))
}

/// The hub's page that shares one file with a client: for a file in the
/// account's folder, inside a matter folder of a drive
/// (`<drive>/Matters/M-1042 …/…`), the address of the hub's Share form for
/// it. The hub signs the person in through the browser: DriveCraft holds no
/// credential of the hub. None for any other file.
pub fn share_url(
    hub: &str,
    local_root: &std::path::Path,
    file: &std::path::Path,
) -> Option<String> {
    use std::path::Component;
    use unicode_normalization::UnicodeNormalization;
    let rel = file.strip_prefix(local_root).ok()?;
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(p) => parts.push(p.to_str()?.nfc().collect::<String>()),
            _ => return None,
        }
    }
    // A file that is only online has a placeholder here (`ondemand::SUFFIX`).
    // The hub knows the file by its own name.
    if let Some(name) = parts.last_mut()
        && let Some(own) = name.strip_suffix(crate::ondemand::SUFFIX)
    {
        *name = own.to_string();
    }
    let matter = parts.get(2)?;
    let digits = matter.strip_prefix("M-")?;
    let n = digits.chars().take_while(char::is_ascii_digit).count();
    let rest = &digits[n..];
    if parts.len() < 4
        || !parts[0].contains('@')
        || parts[1] != "Matters"
        || !(3..=6).contains(&n)
        || !(rest.is_empty() || rest.starts_with(' '))
    {
        return None;
    }
    let path = parts.join("/");
    let mut enc = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            enc.push(b as char);
        } else {
            enc.push_str(&format!("%{b:02X}"));
        }
    }
    Some(format!("{hub}/#/share?path={enc}"))
}

/// The number of the matter whose folder has `path` (in the account):
/// "M-1042" for `<drive>/Matters/M-1042 Harper/a.docx`, and for the folder.
pub fn matter_of(path: &str) -> Option<&str> {
    let mut parts = path.split('/');
    let (drive, matters, folder) = (parts.next()?, parts.next()?, parts.next()?);
    let number = crate::browse::matter_name(folder).0;
    (drive.contains('@') && matters == crate::browse::MATTERS && !number.is_empty())
        .then_some(number)
}

/// The page of a matter in the hub, or the page of Legwork (the assistant)
/// for the documents of that matter.
pub fn matter_url(hub: &str, number: &str, legwork: bool) -> String {
    match legwork {
        true => format!("{hub}/#/legwork/legal/{number}"),
        false => format!("{hub}/#/matter/{number}"),
    }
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
    use std::path::Path;

    #[test]
    fn share_url_for_a_matter_file() {
        let root = Path::new("/Users/sam/DriveCraft/Deskwork");
        let file = root.join("documents@firm.test/Matters/M-1042 Test Harper - will/Letter.docx");
        assert_eq!(
            share_url("https://deskwork.lab.example", root, &file),
            Some(
                "https://deskwork.lab.example/#/share?path=documents%40firm.test%2FMatters%2FM-1042%20Test%20Harper%20-%20will%2FLetter.docx"
                    .into()
            )
        );
        let deeper = root.join("documents@firm.test/Matters/M-1042/Drafts/v2.docx");
        assert!(share_url("https://deskwork.lab.example", root, &deeper).is_some());
    }

    /// A file that is only online is a placeholder here. The hub knows the
    /// file by its own name.
    #[test]
    fn share_url_for_a_file_that_is_only_online() {
        let root = Path::new("/r");
        let folder = root.join("documents@firm.test/Matters/M-1042 Harper");
        let url = share_url(
            "https://hub.example",
            root,
            &folder.join("a.pdf.drivecraft"),
        );
        assert_eq!(
            url,
            share_url("https://hub.example", root, &folder.join("a.pdf"))
        );
        assert!(url.is_some());
        let closed = root.join("documents@firm.test/Matters/M-1042 Harper.drivecraft");
        assert_eq!(share_url("https://hub.example", root, &closed), None);
    }

    #[test]
    fn a_path_gives_its_matter() {
        let m = "documents@firm.test/Matters/M-1042 Harper";
        assert_eq!(matter_of(m), Some("M-1042"));
        assert_eq!(matter_of(&format!("{m}/Drafts/a.docx")), Some("M-1042"));
        for other in [
            "documents@firm.test/Matters",
            "documents@firm.test/Team/M-1042 x/a",
            "documents@firm.test/Matters/Old/a",
            "Docs/Matters/M-1042/a",
        ] {
            assert_eq!(matter_of(other), None, "{other}");
        }
        let hub = "https://deskwork.x";
        assert_eq!(
            matter_url(hub, "M-1042", false),
            "https://deskwork.x/#/matter/M-1042"
        );
        assert_eq!(
            matter_url(hub, "M-1042", true),
            "https://deskwork.x/#/legwork/legal/M-1042"
        );
    }

    #[test]
    fn share_url_refuses_outside_matters() {
        let root = Path::new("/Users/sam/DriveCraft/Deskwork");
        let hub = "https://deskwork.lab.example";
        for p in [
            "documents@firm.test/Team/rota.xlsx",
            "documents@firm.test/Matters/loose.txt",
            "documents@firm.test/Matters/Old cases/x.pdf",
            "documents@firm.test/Matters/M-1042 Test Harper - will",
            "Matters/M-1042/x.pdf",
        ] {
            assert_eq!(share_url(hub, root, &root.join(p)), None, "{p}");
        }
        let elsewhere = Path::new("/Users/sam/Desktop/documents@firm.test/Matters/M-1042/x.pdf");
        assert_eq!(
            share_url(hub, root, elsewhere),
            None,
            "outside the account folder"
        );
        let sneaky = root.join("documents@firm.test/Matters/M-1042/../../../etc/x.pdf");
        assert_eq!(share_url(hub, root, &sneaky), None, "no parent parts");
    }

    #[test]
    fn share_url_encodes_names() {
        let root = Path::new("/r");
        let file = root.join("documents@firm.test/Matters/M-1042 A&B/re\u{301}sume\u{301} #2?.pdf");
        let url = share_url("https://hub.example", root, &file).unwrap_or_default();
        assert!(url.ends_with("%2Fr%C3%A9sum%C3%A9%20%232%3F.pdf"), "{url}");
        assert!(url.contains("M-1042%20A%26B"), "{url}");
    }

    #[test]
    fn hub_for_follows_the_server_domain() {
        assert_eq!(
            hub_for("https://mail.lab.d1g1.co.uk", None),
            Some("https://deskwork.lab.d1g1.co.uk".into())
        );
        assert_eq!(
            hub_for("https://files.firm.example:8443", None),
            Some("https://deskwork.firm.example".into())
        );
        assert_eq!(
            hub_for(
                "https://mail.lab.d1g1.co.uk",
                Some(" https://hub.firm.example/ ")
            ),
            Some("https://hub.firm.example".into()),
            "the setting wins"
        );
        assert_eq!(
            hub_for(
                "https://mail.lab.d1g1.co.uk",
                Some("http://hub.firm.example")
            ),
            None,
            "https only"
        );
        assert_eq!(hub_for("http://localhost:8080", None), None);
    }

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
