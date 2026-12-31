//! The files that the user has open in a Craft app, for "Jo has this open"
//! (`drivecraft_core::open_files`): the marker goes when the user closed the
//! file and the last save is online.
//!
//! No Craft app says that it closed a file. So DriveCraft looks at the program
//! that it started: when it ends, the file is closed. A program can also give
//! the file to a window that runs already, and end at once. Then the file
//! counts as open until `QUIET` after its last change.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant, SystemTime};

/// A program that ends sooner gave the file to another one.
const HANDED_OVER: Duration = Duration::from_secs(10);
/// Without a program to look at, a file is open for this time after its last
/// change.
const QUIET: Duration = Duration::from_secs(30 * 60);
/// On a Mac, an app runs on after its last window. No file is open for ever.
const LONGEST: Duration = Duration::from_secs(4 * 3600);
/// The time for the last save to go online.
const SAVE: Duration = Duration::from_secs(15);

type Version = Option<(u64, SystemTime)>;

struct Held {
    account: String,
    path: String,
    file: PathBuf,
    app: Option<Child>,
    opened: Instant,
    version: Version,
    changed: Instant,
    closed: bool,
}

#[derive(Default)]
pub struct Holding {
    files: Vec<Held>,
}

fn version(file: &Path) -> Version {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl Holding {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn has(&self, account: &str, path: &str) -> bool {
        let mut files = self.files.iter();
        files.any(|f| f.account == account && f.path == path && !f.closed)
    }

    pub fn add(&mut self, account: &str, path: &str, file: &Path, app: Option<Child>) {
        self.add_at(account, path, file, app, Instant::now());
    }

    fn add_at(&mut self, account: &str, path: &str, file: &Path, app: Option<Child>, now: Instant) {
        // The first program of a file that the user opens again can still run.
        let old = self
            .files
            .iter()
            .position(|f| f.account == account && f.path == path);
        let old = old.map(|i| self.files.remove(i));
        self.files.push(Held {
            account: account.into(),
            path: path.into(),
            file: file.into(),
            app: app.or_else(|| old.and_then(|f| f.app)),
            opened: now,
            version: version(file),
            changed: now,
            closed: false,
        });
    }

    /// The files that the user closed, each one time. `syncs` says that an
    /// account syncs now: the last save must be online first.
    pub fn closed(&mut self, now: Instant, syncs: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        for f in &mut self.files {
            let version = version(&f.file);
            // An editor can delete the file and make it again.
            if version.is_some() && version != f.version {
                f.version = version;
                f.changed = now;
            }
            if let Some(app) = &mut f.app
                && !matches!(app.try_wait(), Ok(None))
            {
                f.closed |= now - f.opened >= HANDED_OVER;
                f.app = None;
            }
            let idle = now - f.changed;
            f.closed |= idle >= if f.app.is_some() { LONGEST } else { QUIET };
        }
        let done = |f: &Held| f.closed && now - f.changed >= SAVE && !syncs(&f.account);
        let gone = self.files.iter().filter(|f| done(f));
        let gone = gone.map(|f| (f.account.clone(), f.path.clone())).collect();
        self.files.retain(|f| !done(f));
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASE: &str = "d@x.test/Matters/M-1 A/Lease.docx";

    /// A program that runs until the test stops it, and one that ends at once.
    fn program(runs: bool) -> Child {
        // The test program itself: no other program is on each system.
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "holding::tests::a_program", "--nocapture"]);
        command.stdout(std::process::Stdio::null());
        if runs {
            command.env("HOLDING_RUNS", "1");
        }
        command.spawn().unwrap()
    }

    /// Not a test: what `program` starts.
    #[test]
    fn a_program() {
        if std::env::var_os("HOLDING_RUNS").is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn stop(holding: &mut Holding) {
        let app = holding.files[0].app.as_mut().unwrap();
        app.kill().unwrap();
        app.wait().unwrap();
    }

    fn after(seconds: u64) -> Instant {
        Instant::now() + Duration::from_secs(seconds)
    }

    fn lease() -> Vec<(String, String)> {
        vec![("a".to_string(), LEASE.to_string())]
    }

    #[test]
    fn a_file_is_open_until_its_program_ends() {
        let file = std::env::temp_dir().join(format!("holding-{}-a.docx", std::process::id()));
        std::fs::write(&file, "1").unwrap();
        let mut holding = Holding::default();
        holding.add("a", LEASE, &file, Some(program(true)));
        assert!(holding.closed(after(3600), |_| false).is_empty());
        assert!(holding.has("a", LEASE));
        stop(&mut holding);
        assert!(holding.closed(after(3700), |_| true).is_empty(), "it syncs");
        assert!(!holding.has("a", LEASE));
        assert_eq!(holding.closed(after(3701), |_| false), lease());
        assert!(holding.closed(after(3702), |_| false).is_empty());
    }

    #[test]
    fn the_marker_waits_for_the_last_save() {
        let file = std::env::temp_dir().join(format!("holding-{}-b.docx", std::process::id()));
        std::fs::write(&file, "1").unwrap();
        let mut holding = Holding::default();
        holding.add("a", LEASE, &file, Some(program(true)));
        std::fs::write(&file, "a longer text").unwrap();
        stop(&mut holding);
        assert!(holding.closed(after(100), |_| false).is_empty());
        assert_eq!(holding.closed(after(120), |_| false), lease());
    }

    /// The program gave the file to a window that runs already.
    #[test]
    fn a_program_that_ends_at_once_says_nothing() {
        let mut holding = Holding::default();
        let mut ends = program(false);
        ends.wait().unwrap();
        let file = Path::new("/no such file");
        holding.add("a", LEASE, file, Some(ends));
        assert!(holding.closed(after(2), |_| false).is_empty());
        assert!(holding.closed(after(20 * 60), |_| false).is_empty());
        assert_eq!(holding.closed(after(31 * 60), |_| false), lease());
    }

    #[test]
    fn no_file_is_open_for_ever() {
        let mut holding = Holding::default();
        holding.add("a", LEASE, Path::new("/no such file"), Some(program(true)));
        assert!(holding.closed(after(3 * 3600), |_| false).is_empty());
        let mut app = holding.files[0].app.take().unwrap();
        app.kill().unwrap();
        app.wait().unwrap();
        assert_eq!(holding.closed(after(5 * 3600), |_| false), lease());
    }
}
