//! The cloud providers that DriveCraft can add as accounts.
//!
//! Most providers are rclone backends with a sign-in in the browser
//! (OAuth), so `rclone config create <id> <backend> <options>` is the whole
//! setup. Some need one value from the user first (`Provider::field`).
//! Some sign in with a password and a code in DriveCraft (`SignIn::Password`).
//! Nextcloud uses its own Login Flow in the browser (`SignIn::LoginFlow`).
//! SFTP servers sign in with a key of this computer (`SignIn::SshKey`).
//! S3 storage signs in with an access key (`SignIn::Keys`).
//! pixeldrain signs in with an API key from its website (`SignIn::ApiKey`).
//! Koofr signs in with an app password from its website
//! (`SignIn::AppPassword`).
//! Google Drive signs in in the browser with a Google app of the user
//! (`SignIn::OwnClient`).
//! The NAS drives of Synology and QNAP use SMB with a user name and a
//! password (`SignIn::Share`).
//! Deskwork uses WebDAV with an email address and an app password
//! (`SignIn::Deskwork`).
//! bisync needs modification times that rclone can set, or hashes (see
//! https://rclone.org/overview/). A provider without them (Mega) has
//! `computer_wins`: this computer is the master of the account.
//! Not added: Filen (rclone keeps the password, and the API key comes from
//! the Filen CLI), OpenDrive (rclone keeps the password of the account), and
//! FileLu and Internxt (no modification times and no hashes).
//! The labels and hints are English: the UI translates them (`i18n::t`).

use crate::i18n::later;

pub struct Provider {
    /// The ID of the provider in the settings, for example "drive". It is
    /// also the first rclone remote name of its accounts.
    pub id: &'static str,
    /// The rclone backend, for example "drive", or "webdav" for Nextcloud.
    /// Two providers with the same backend need a `vendor` option each, or
    /// one without it (`provider_of_remote`).
    pub backend: &'static str,
    /// The name of the service, for example "Google Drive".
    pub label: &'static str,
    /// rclone options for `config create`, as key and value.
    pub options: &'static [(&'static str, &'static str)],
    /// False hides the sign-in button. Existing accounts continue to work.
    pub available: bool,
    /// A value that the user types before the sign-in.
    pub field: Option<Field>,
    pub sign_in: SignIn,
    /// True when rclone cannot set modification times on the provider
    /// (`Precision` is `ModTimeNotSupported`). Then bisync cannot find the
    /// newer version, so this computer is the master: a resync keeps the
    /// local version of each different file, a conflict keeps both versions,
    /// and an online change that keeps the size is not found.
    pub computer_wins: bool,
}

/// How the user signs in to a provider.
pub enum SignIn {
    /// On the website of the provider, in the browser (OAuth).
    Browser,
    /// With a user name and a password in DriveCraft, and then a code that
    /// the provider sends. The password goes to rclone through its local
    /// API, never on a command line. After the sign-in, DriveCraft removes
    /// it from the rclone file: rclone continues with the session of the
    /// provider. When the provider ends that session, the user signs in
    /// again (`Account::needs_sign_in`).
    Password {
        /// The rclone options for the user name and the password.
        user_key: &'static str,
        password_key: &'static str,
        /// The name of the user name, for example "Apple ID".
        user_label: &'static str,
        /// What the user must know before the sign-in.
        hint: &'static str,
        /// An optional code that goes with the password (the rclone option
        /// and its label), for example the 2FA code of Mega.
        code: Option<(&'static str, &'static str)>,
        /// The rclone options of the session. A new sign-in removes them
        /// first, and starts rclone again after it, because rclone keeps
        /// the session in memory (Mega).
        session_keys: &'static [&'static str],
    },
    /// Nextcloud Login Flow v2 (`nextcloud.rs`): the user signs in on the
    /// server, in the browser, and approves DriveCraft. The server gives an
    /// app password for this device, and DriveCraft gives it to rclone. The
    /// `Field` of the provider is the server address.
    LoginFlow,
    /// SFTP with a key of this computer (`sftp.rs`). The user types the
    /// password one time. It goes to rclone through its local API, never on
    /// a command line. DriveCraft adds the public key to
    /// `.ssh/authorized_keys` on the server, then removes the password from
    /// the rclone file. The private key stays in the settings folder. When
    /// the server refuses the key, the user signs in again.
    SshKey {
        /// The name of the user name, for example "User name".
        user_label: &'static str,
        /// What the user must know before the sign-in.
        hint: &'static str,
    },
    /// S3-compatible storage (`s3.rs`): the server address, the region,
    /// the bucket (with an optional folder), and an access key. S3 has no
    /// session, so the keys stay in the rclone file. A sign-in again
    /// changes only the keys: the server and the bucket stay.
    Keys,
    /// One API key that the user makes on the website of the provider
    /// (pixeldrain, `pixeldrain.rs`). The provider has no session, so the
    /// key stays in the rclone file, like the keys of S3.
    ApiKey {
        /// The rclone option of the key.
        key: &'static str,
        /// What the user must know before the sign-in.
        hint: &'static str,
        /// The page where the user makes a key.
        page: &'static str,
    },
    /// The email of the account, and an app password that the user makes on
    /// the website of the provider (Koofr, `koofr.rs`). The provider has no
    /// session, so the app password stays in the rclone file, obscured. A
    /// sign-in again changes only the app password: a different user has
    /// different files.
    AppPassword {
        /// The rclone options for the email and the app password.
        user_key: &'static str,
        password_key: &'static str,
        /// What the user must know before the sign-in.
        hint: &'static str,
        /// The page where the user makes an app password.
        page: &'static str,
    },
    /// A sign-in in the browser with an OAuth app that the user makes
    /// (Google Drive, `google.rs`): the user types its client ID and client
    /// secret first. They go to rclone through its local API, and stay in
    /// the rclone file, because rclone needs them for each new access
    /// token. A sign-in again can change them, for example after the user
    /// deleted the old app.
    OwnClient {
        /// What the user must know before the sign-in.
        hint: &'static str,
        /// The steps to make the app.
        steps: &'static [Step],
    },
    /// A shared folder of a NAS over SMB (`nas.rs`): the server address
    /// (`Provider::field`), an optional port, the shared folder (with an
    /// optional folder in it), the user name, and the password. SMB has no
    /// session, so the password stays in the rclone file (obscured). A
    /// sign-in again changes only the password, and the port if the user
    /// types one: the server and the shared folder stay.
    Share {
        /// What the user must know before the sign-in.
        hint: &'static str,
        /// An example of a shared folder, for the form.
        share_example: &'static str,
    },
    /// The file storage of a Deskwork server (`deskwork.rs`): the server
    /// address (`Provider::field`), the email address, and an app password
    /// of the server. WebDAV has no session, so the app password stays in
    /// the rclone file (obscured), like the password of a NAS. A sign-in
    /// again changes only the app password: the server and the user stay.
    Deskwork {
        /// What the user must know before the sign-in.
        hint: &'static str,
    },
}

/// One step that the user does outside DriveCraft, with the page where the
/// user does it.
pub struct Step {
    pub text: &'static str,
    pub page: Option<&'static str>,
}

/// One value that the user types before the sign-in, for example the
/// server address of Nextcloud.
pub struct Field {
    /// The rclone option. For `SignIn::LoginFlow`, the value is the server
    /// address, and DriveCraft makes the rclone option from it.
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// What the value may contain.
    pub check: fn(&str) -> bool,
}

impl Field {
    /// The value without spaces at the ends, if it is valid.
    pub fn accept(&self, value: &str) -> Option<String> {
        let value = value.trim();
        (!value.is_empty() && (self.check)(value)).then(|| value.to_string())
    }
}

fn nextcloud_server(value: &str) -> bool {
    crate::nextcloud::server(value).is_some()
}

fn sftp_server(value: &str) -> bool {
    crate::sftp::server(value).is_some()
}

fn nas_server(value: &str) -> bool {
    crate::nas::server(value).is_some()
}

fn deskwork_server(value: &str) -> bool {
    crate::deskwork::server(value).is_some()
}

/// The rclone options that tell two providers with the same backend
/// apart: `vendor` (WebDAV), or `description` (SMB has no `vendor`).
const MARKER_KEYS: &[&str] = &["vendor", "description"];

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "onedrive",
        backend: "onedrive",
        label: "OneDrive",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "drive",
        backend: "drive",
        label: "Google Drive",
        // Full access to "My Drive". Google Docs, Sheets, and Slides are not
        // real files: a local export of them is not safe in a two-way sync
        // (deleting the export deletes the document). They stay only online.
        options: &[("scope", "drive"), ("skip_gdocs", "true")],
        available: true,
        field: None,
        // rclone's shared Google client ID stops working during 2026, and
        // rclone 1.76 refuses it by default. DriveCraft has no client ID of
        // its own (the "drive" scope needs Google's review), so the user
        // makes a Google app (`google.rs`).
        sign_in: SignIn::OwnClient {
            hint: later(
                "DriveCraft signs in with a Google app of your own. Make the app one time in \
                 Google Cloud, with these steps. Only you use the app, so Google does not review \
                 it.",
            ),
            steps: crate::google::STEPS,
        },
        computer_wins: false,
    },
    Provider {
        id: "dropbox",
        backend: "dropbox",
        label: "Dropbox",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "box",
        backend: "box",
        label: "Box",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "pcloud",
        backend: "pcloud",
        label: "pCloud",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "kdrive",
        backend: "kdrive",
        label: "kDrive",
        options: &[],
        available: true,
        // rclone needs the drive ID (`drive_id`). DriveCraft gets it after
        // the sign-in (`kdrive.rs`), so the user types no number.
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "hidrive",
        backend: "hidrive",
        label: "HiDrive",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "yandex",
        backend: "yandex",
        label: "Yandex Disk",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Browser,
        computer_wins: false,
    },
    Provider {
        id: "iclouddrive",
        backend: "iclouddrive",
        label: "iCloud Drive",
        options: &[("service", "drive")],
        // "Access iCloud Data on the Web" must be on, and the trust token of
        // Apple ends after 30 days.
        available: true,
        field: None,
        sign_in: SignIn::Password {
            user_key: "apple_id",
            password_key: "password",
            user_label: later("Apple ID"),
            hint: later(
                "Use your normal Apple Account password, not an app-specific password. \
                 On your iPhone, turn on Settings > Apple Account > iCloud > \
                 Access iCloud Data on the Web.",
            ),
            code: None,
            session_keys: &[],
        },
        computer_wins: false,
    },
    Provider {
        id: "mega",
        backend: "mega",
        label: "MEGA",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::Password {
            user_key: "user",
            password_key: "pass",
            user_label: later("Email"),
            hint: later("Use the email and the password of your MEGA account."),
            code: Some((
                "2fa",
                later("Two-factor code (only if your account uses it)"),
            )),
            session_keys: &["session_id", "master_key"],
        },
        // rclone cannot set modification times on MEGA.
        computer_wins: true,
    },
    Provider {
        id: "nextcloud",
        // With `vendor = nextcloud`, rclone sets modification times and
        // reads the SHA1 and MD5 hashes of the server.
        backend: "webdav",
        label: "Nextcloud",
        options: &[("vendor", "nextcloud")],
        available: true,
        field: Some(Field {
            key: "url",
            label: later("Server address"),
            hint: later("The address of your Nextcloud, for example cloud.example.com."),
            check: nextcloud_server,
        }),
        sign_in: SignIn::LoginFlow,
        computer_wins: false,
    },
    Provider {
        id: "sftp",
        // rclone sets modification times (1 second). It reads MD5 and SHA1
        // with `md5sum` and `sha1sum` on the server, if the server has a
        // shell: then it checks each upload (one command for each file, not
        // in the file lists).
        backend: "sftp",
        label: "SFTP",
        options: &[],
        available: true,
        field: Some(Field {
            key: "host",
            label: later("Server address"),
            hint: later(
                "The address of your SFTP server, for example sftp.example.com or \
                 192.168.1.20.",
            ),
            check: sftp_server,
        }),
        sign_in: SignIn::SshKey {
            user_label: later("User name"),
            hint: later("The server must accept a sign-in with a password and with an SSH key."),
        },
        computer_wins: false,
    },
    Provider {
        id: "s3",
        // rclone keeps the modification times in the metadata of each file,
        // and gives MD5 hashes. The sign-in sets rclone's `provider` option
        // from the server address (`s3::vendor`).
        backend: "s3",
        label: "S3",
        // Never make a bucket: a wrong name must fail, not make a new one.
        options: &[("no_check_bucket", "true")],
        available: true,
        field: None,
        sign_in: SignIn::Keys,
        computer_wins: false,
    },
    Provider {
        id: "pixeldrain",
        // The personal filesystem (`root_folder_id` "me", the default).
        // rclone sets modification times (1 millisecond) and reads SHA-256
        // hashes. Not tested with a real account yet: the user decided to
        // make it available, and the reporter of issue #27 tests it.
        backend: "pixeldrain",
        label: "pixeldrain",
        options: &[],
        available: true,
        field: None,
        sign_in: SignIn::ApiKey {
            key: "api_key",
            hint: later(
                "DriveCraft syncs the filesystem of pixeldrain. It needs the Prepaid plan or a \
                 Pro subscription. Make an API key on the website of pixeldrain, then paste it \
                 here.",
            ),
            page: crate::pixeldrain::API_KEYS_PAGE,
        },
        computer_wins: false,
    },
    Provider {
        id: "koofr",
        // rclone sets modification times (1 millisecond) and reads MD5
        // hashes.
        backend: "koofr",
        label: "Koofr",
        options: &[("provider", "koofr")],
        available: true,
        field: None,
        sign_in: SignIn::AppPassword {
            user_key: "user",
            password_key: "password",
            hint: later(
                "DriveCraft needs a separate password, not the password of your Koofr account. \
                 Make it on the website of Koofr, then paste it here.",
            ),
            page: crate::koofr::APP_PASSWORDS_PAGE,
        },
        computer_wins: false,
    },
    Provider {
        id: "synology",
        // SMB (`nas.rs`): rclone sets modification times (1 ms), no hashes.
        // `description` marks the remote, because QNAP uses the same
        // backend (`provider_of_remote`).
        backend: "smb",
        label: "Synology NAS",
        options: &[("description", "DriveCraft: Synology NAS")],
        available: true,
        field: Some(Field {
            key: "host",
            label: later("Server address"),
            hint: later(
                "The name or the IP address of your NAS, for example nas.local or \
                 192.168.1.20.",
            ),
            check: nas_server,
        }),
        sign_in: SignIn::Share {
            hint: later(
                "Use a user of the NAS with access to the shared folder. SMB must be on: \
                 Control Panel > File Services > SMB.",
            ),
            share_example: "home/Documents",
        },
        computer_wins: false,
    },
    Provider {
        id: "qnap",
        backend: "smb",
        label: "QNAP NAS",
        options: &[("description", "DriveCraft: QNAP NAS")],
        available: true,
        field: Some(Field {
            key: "host",
            label: later("Server address"),
            hint: later(
                "The name or the IP address of your NAS, for example nas.local or \
                 192.168.1.20.",
            ),
            check: nas_server,
        }),
        sign_in: SignIn::Share {
            hint: later(
                "Use a user of the NAS with access to the shared folder. SMB must be on: \
                 Control Panel > Network & File Services > Win/Mac/NFS/WebDAV.",
            ),
            share_example: "Public/Documents",
        },
        computer_wins: false,
    },
    Provider {
        id: "deskwork",
        // WebDAV of Stalwart (`deskwork.rs`). `vendor = owncloud`: rclone
        // then trusts the modification times of the server (precision 1 s).
        // `description` marks the remote: a plain ownCloud server is not a
        // Deskwork server (`provider_of_remote`).
        backend: "webdav",
        label: "Deskwork",
        options: &[
            ("vendor", "owncloud"),
            ("description", "DriveCraft: Deskwork"),
        ],
        available: true,
        field: Some(Field {
            key: "url",
            label: later("Server address"),
            hint: later("The address of the Deskwork mail server, for example mail.firm.example."),
            check: deskwork_server,
        }),
        sign_in: SignIn::Deskwork {
            hint: later(
                "Use your work email address and an app password of the Deskwork server. This \
                 computer must reach the server, for example through the VPN of the firm.",
            ),
        },
        computer_wins: false,
    },
];

/// The providers that the user can add now.
pub fn available_providers() -> impl Iterator<Item = &'static Provider> {
    PROVIDERS.iter().filter(|p| p.available)
}

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// The provider of an rclone remote, from its type and its marker option
/// (`vendor` or `description`, `MARKER_KEYS`). A provider without a marker
/// takes only remotes without one. `marker` gives the value of an option
/// of the remote.
pub fn provider_of_remote<'a>(
    backend: &str,
    marker: impl Fn(&str) -> Option<&'a str>,
) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| {
        p.backend == backend
            && MARKER_KEYS
                .iter()
                .all(|key| p.options.iter().find(|(k, _)| k == key).map(|(_, v)| *v) == marker(key))
    })
}

/// The name that the user sees for a provider.
pub fn provider_label(id: &str) -> &str {
    provider(id).map_or(id, |p| p.label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_is_complete_and_unique() {
        let mut ids: Vec<_> = PROVIDERS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PROVIDERS.len());
        assert_eq!(provider_label("kdrive"), "kDrive");
        assert_eq!(provider_label("unknown"), "unknown");
    }

    #[test]
    fn only_mega_lets_this_computer_win() {
        // rclone cannot set modification times only on MEGA. A different
        // provider with `computer_wins` would lose the "newer" rule.
        let winners: Vec<_> = PROVIDERS
            .iter()
            .filter(|p| p.computer_wins)
            .map(|p| p.id)
            .collect();
        assert_eq!(winners, ["mega"]);
    }

    #[test]
    fn remotes_map_to_providers() {
        let id = |backend, vendor: Option<&'static str>| {
            provider_of_remote(backend, |k| (k == "vendor").then_some(vendor).flatten())
                .map(|p| p.id)
        };
        let nas = |description: Option<&'static str>| {
            provider_of_remote("smb", |k| {
                (k == "description").then_some(description).flatten()
            })
            .map(|p| p.id)
        };
        assert_eq!(nas(Some("DriveCraft: Synology NAS")), Some("synology"));
        assert_eq!(nas(Some("DriveCraft: QNAP NAS")), Some("qnap"));
        assert_eq!(nas(Some("my share")), None);
        let webdav = |vendor: Option<&'static str>, description: Option<&'static str>| {
            provider_of_remote("webdav", |k| match k {
                "vendor" => vendor,
                "description" => description,
                _ => None,
            })
            .map(|p| p.id)
        };
        assert_eq!(
            webdav(Some("owncloud"), Some("DriveCraft: Deskwork")),
            Some("deskwork")
        );
        assert_eq!(webdav(Some("owncloud"), None), None);
        assert_eq!(
            webdav(Some("nextcloud"), Some("DriveCraft: Deskwork")),
            None
        );
        assert_eq!(nas(None), None);
        assert_eq!(id("onedrive", None), Some("onedrive"));
        assert_eq!(id("webdav", Some("nextcloud")), Some("nextcloud"));
        assert_eq!(id("webdav", Some("owncloud")), None);
        assert_eq!(id("webdav", None), None);
        assert_eq!(id("s3", None), Some("s3"));
        assert_eq!(id("sftp", None), Some("sftp"));
        assert_eq!(id("sftp", Some("other")), None);
        assert_eq!(id("pixeldrain", None), Some("pixeldrain"));
        assert_eq!(id("koofr", None), Some("koofr"));
    }

    #[test]
    fn the_sftp_field_is_a_server_address() {
        let field = provider("sftp").and_then(|p| p.field.as_ref()).unwrap();
        assert!(field.accept(" sftp.example.com:2222 ").is_some());
        assert_eq!(field.accept("--config=/etc/x"), None);
        assert_eq!(field.accept("user@sftp.example.com"), None);
    }

    #[test]
    fn the_nas_fields_are_server_addresses() {
        for id in ["synology", "qnap"] {
            let field = provider(id).and_then(|p| p.field.as_ref()).unwrap();
            assert!(field.accept(" 192.168.1.20:4450 ").is_some());
            assert!(field.accept("\\\\ds920").is_some());
            assert_eq!(field.accept("--config=/etc/x"), None);
            assert_eq!(field.accept("\\\\ds920\\home"), None);
        }
    }

    #[test]
    fn the_nextcloud_field_is_a_server_address() {
        let field = provider("nextcloud")
            .and_then(|p| p.field.as_ref())
            .unwrap();
        assert!(field.accept(" cloud.example.com ").is_some());
        assert_eq!(field.accept("http://cloud.example.com"), None);
        assert_eq!(field.accept("--config=/etc/x"), None);
    }

    #[test]
    fn the_deskwork_field_is_a_server_address() {
        let p = provider("deskwork").unwrap();
        assert!(matches!(p.sign_in, SignIn::Deskwork { .. }));
        assert!(!p.computer_wins);
        let field = p.field.as_ref().unwrap();
        assert_eq!(
            field.accept(" mail.firm.example ").as_deref(),
            Some("mail.firm.example")
        );
        assert_eq!(field.accept("http://mail.firm.example"), None);
        assert_eq!(field.accept("--config=/etc/x"), None);
    }
}
