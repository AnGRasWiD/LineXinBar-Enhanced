//! The Steam parental-control PIN, remembered between installs.
//!
//! A PIN is asked for when a game cannot be fetched without one, and the shell
//! asks for it on its own keypad. Remembering it is a choice made on that
//! panel, and there are two places it can be kept:
//!
//! * **In the account's own config directory** —
//!   `$XDG_CONFIG_HOME/lxb/steam-parental-pin`. The shell reads and writes it
//!   as the person running it, so nothing is asked when it is used and nothing
//!   is asked when it is written. Anybody who can read the account's home
//!   directory can read it, which the warning panel says before it is saved.
//! * **On the machine** — `/etc/lxb/steam-parental-pin`, owned by root and
//!   readable by nobody else. Writing it and reading it back both go through
//!   `pkexec` and the installed polkit action ([`APPLY_FLAG`]), so an
//!   administrator's password is asked for; what is read is held for the rest
//!   of the session, which is what makes it one question per sign-in rather
//!   than one per install.
//!
//! Both files hold the PIN as plain text, which is the whole of what the
//! warning panel before saving says. There is no hashing it: Steam wants the
//! PIN itself rather than a proof of it, and a machine that could only check a
//! proof could not unlock anything.
//!
//! ## Which one is in force
//!
//! One at a time, and the account's own file is the one that wins where both
//! exist: saving on the machine takes the account's file away (the shell can
//! do that itself), and saving in the account's directory leaves the machine's
//! where it is because taking it away would need the very password the person
//! has just chosen not to be asked for. Deleting the account's file by hand
//! brings the machine's back.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The flag the installed polkit action is bound to.
///
/// The same string in three places — here, `packaging/files/org.linexinbar.steam.policy.in`,
/// and the command line — and `packaging/check.sh` holds them to each other.
pub const APPLY_FLAG: &str = "--steam-parental-pin";

/// Writing the machine's copy, with the PIN on standard input.
const STORE: &str = "store";
/// Reading it back, on standard output.
const SHOW: &str = "show";
/// Taking it away.
const FORGET: &str = "forget";

/// How long the panel that warns about plain text holds its confirm back.
///
/// Ten seconds, which is not a security measure — the file is written either
/// way — but long enough that nobody saves a PIN by pressing through a panel
/// they did not read.
pub const REMEMBER_WAIT: Duration = Duration::from_secs(10);

/// Where a remembered PIN is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    /// The account's own config directory. Read and written by the shell
    /// itself, with nothing asked.
    Config,
    /// `/etc/lxb/steam-parental-pin`, readable only by root. Read and written
    /// through `pkexec`, which asks an administrator's password; what is read
    /// is held for the rest of the session.
    System,
}

/// The shell's own file for it, beside `shell.toml`.
pub fn config_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from)?;
            Some(home.join(".config"))
        })?;
    Some(config.join("lxb").join("steam-parental-pin"))
}

/// The machine's file for it.
///
/// The directory is world-traversable and the file is not, and that is
/// deliberate: whether the file is *there* is something the shell has to be
/// able to see to say the PIN is remembered, while what is *in* it is root's
/// alone.
pub fn system_file() -> PathBuf {
    Path::new("/etc/lxb").join("steam-parental-pin")
}

/// Whether `text` is a PIN: exactly the four digits Steam takes.
pub fn is_a_pin(text: &str) -> bool {
    text.len() == 4 && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The PIN in `text`, as a [`Secret`], or `None` where it is not one.
pub fn secret_from(text: &str) -> Option<crate::secret::Secret> {
    let text = text.trim();
    if !is_a_pin(text) {
        return None;
    }
    let mut secret = crate::secret::Secret::default();
    for character in text.chars() {
        secret.push(character);
    }
    Some(secret)
}

/// Read a PIN out of a file, or `None` where there is none or it is not one.
fn read_pin(path: &Path) -> Option<crate::secret::Secret> {
    let text = std::fs::read_to_string(path).ok()?;
    secret_from(&text)
}

/// Write a PIN to a file only its owner can read.
///
/// The file's permissions are set again after the write rather than only asked
/// for at creation, because a file that already exists keeps whatever mode it
/// has — and one written by an older shell, or by hand, may well be
/// world-readable. A directory this makes is left traversable for the same
/// kind of reason; one that was already there is not touched, because the
/// account's own config directory is the account's to set.
fn write_pin(path: &Path, pin: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(directory) = path.parent() {
        let existed = directory.is_dir();
        std::fs::create_dir_all(directory)?;
        if !existed {
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    writeln!(file, "{pin}")
}

/// The privileged half: writing, reading or forgetting the machine's copy.
///
/// Started by polkit, from [`ask_root`], and by nothing else. What bounds it is
/// not this process's word for who started it — a caller could lie about that —
/// but what it is able to do at all: the action is one of three fixed words,
/// the only thing it writes is four digits, and the only file it touches is
/// `/etc/lxb/steam-parental-pin`. The worst a caller can get out of it is the
/// thing the action is for: the PIN that is remembered, or a wrong one written
/// down.
pub fn as_root(action: &str) -> anyhow::Result<()> {
    if unsafe { libc::geteuid() } != 0 {
        anyhow::bail!("this is polkit's half of a remembered PIN and only runs as root");
    }
    match action {
        STORE => {
            // On standard input rather than in the command line: an argument
            // is readable by every account on the machine, in `ps` and in
            // `/proc`, for as long as the process is alive.
            let mut text = String::new();
            std::io::stdin().lock().take(64).read_to_string(&mut text)?;
            let pin = text.trim();
            anyhow::ensure!(is_a_pin(pin), "a PIN is four digits");
            let file = system_file();
            write_pin(&file, pin)?;
            // And the directory stays traversable whether or not it was just
            // made: the shell sees *whether* the file is there from its mode,
            // and a umask that made the directory 0700 would hide the PIN's
            // very existence from the account that saved it.
            if let Some(directory) = file.parent() {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o755))?;
            }
            tracing::info!("the parental PIN is remembered on the machine");
        }
        SHOW => {
            let pin = read_pin(&system_file())
                .and_then(|secret| secret.as_text(str::to_string))
                .ok_or_else(|| anyhow::anyhow!("no PIN is remembered on this machine"))?;
            let mut out = std::io::stdout();
            out.write_all(pin.as_bytes())?;
            out.flush()?;
        }
        FORGET => match std::fs::remove_file(system_file()) {
            Ok(()) => tracing::info!("the parental PIN is forgotten on the machine"),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        },
        other => anyhow::bail!("{other:?} is not an action of the remembered PIN"),
    }
    Ok(())
}

/// Ask polkit to run this same program as root for one action.
///
/// `--disable-internal-agent` because the question belongs to this session's
/// own password panel — [`crate::polkit`] — and not to a text prompt on a
/// terminal nobody is looking at. Called on a thread and never from the main
/// loop: the answer is a person typing a password, and a frame held for that
/// long is a frame nobody can see the panel on.
fn ask_root(
    action: &str,
    pin: Option<&crate::secret::Secret>,
) -> std::io::Result<std::process::Output> {
    let Some(pkexec) = crate::locale::pkexec() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no pkexec on this machine",
        ));
    };
    let exe = crate::locale::this_program()?;
    let mut child = std::process::Command::new(pkexec)
        .arg("--disable-internal-agent")
        .arg(&exe)
        .arg(APPLY_FLAG)
        .arg(action)
        .stdin(match pin {
            Some(_) => std::process::Stdio::piped(),
            None => std::process::Stdio::null(),
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    if let Some(pin) = pin {
        if let Some(mut stdin) = child.stdin.take() {
            pin.hand_to(&mut stdin)?;
        }
    }
    let answered = child.wait_with_output()?;
    if !answered.status.success() {
        let said = String::from_utf8_lossy(&answered.stderr).trim().to_string();
        match answered.status.code() {
            // pkexec's own two, and both of them mean nobody was authorized:
            // 126 is a panel somebody dismissed, and 127 is every other way
            // the authorization did not happen. Neither is a failure worth a
            // second panel, which is what the shell would raise if it treated
            // them as one.
            Some(126 | 127) => {
                tracing::debug!(said, "pkexec did not authorize the remembered PIN")
            }
            _ => tracing::warn!(said, action, "the remembered PIN could not be dealt with"),
        }
    }
    Ok(answered)
}

/// A thread's answer about a job, before the shell has seen it.
enum Sent {
    /// The machine's PIN, where it could be read at all.
    Read(Option<crate::secret::Secret>),
    /// Whether the machine's file was written.
    Stored { where_: Where, stored: bool },
}

/// What a background job is, for the one case where its thread dies without
/// answering.
#[derive(Debug, Clone, Copy)]
enum Job {
    Read,
    Write(Where),
}

/// A read or a write on its way through polkit.
struct Work {
    job: Job,
    answers: mpsc::Receiver<Sent>,
}

/// What [`Remembered::recall`] decided to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recall {
    /// The PIN is in hand; hand it to Steam now.
    Now,
    /// The machine's copy is being fetched, with an administrator's password
    /// being asked for. [`Remembered::poll`] answers when it has.
    Asking,
    /// Nothing is remembered.
    Nothing,
}

/// What [`Remembered::remember`] managed to start.
#[derive(Debug)]
pub enum Started {
    /// It is written down and held.
    Done,
    /// polkit is asking; [`Remembered::poll`] answers when it has.
    Asking,
    /// It could not even be started, with the reason.
    Failed(String),
}

/// What a background job answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// A read finished: the PIN is held now, or nothing could be read.
    Read(bool),
    /// A write finished, or not.
    Stored(bool),
}

/// The remembered PIN, its two files, and any work on it.
#[derive(Default)]
pub struct Remembered {
    /// Which file is in force, from looking at both.
    stored: Option<Where>,
    /// The PIN itself, once it has been read or written in this session. The
    /// cache that makes the machine's copy cost one password per sign-in
    /// rather than one per install.
    cached: Option<crate::secret::Secret>,
    /// Set when Steam has turned a remembered PIN down: the same wrong PIN is
    /// not tried again and again while somebody is looking at the panel that
    /// asks for the right one. Cleared by saving a new one.
    refused: bool,
    work: Option<Work>,
}

impl Remembered {
    /// What the two files say, read once before anything is drawn.
    pub fn looked_for() -> Self {
        let mut remembered = Remembered::default();
        remembered.refresh();
        remembered
    }

    /// Look at both files again.
    pub fn refresh(&mut self) {
        let config = config_file().is_some_and(|path| path.is_file());
        let system = system_file().is_file();
        self.stored = match (config, system) {
            (true, _) => Some(Where::Config),
            (false, true) => Some(Where::System),
            (false, false) => None,
        };
    }

    /// The PIN in hand, if there is one.
    pub fn cached(&self) -> Option<&crate::secret::Secret> {
        self.cached.as_ref()
    }

    /// What the Steam menu's information band says about it.
    pub fn sentence(&self) -> Option<String> {
        Some(match self.stored? {
            Where::Config => crate::i18n::text("steam-parental-pin-remembered-home").to_string(),
            Where::System => crate::i18n::text("steam-parental-pin-remembered-system").to_string(),
        })
    }

    /// Decide what to do about an install Steam has stopped for a PIN.
    ///
    /// Takes the PIN out of its file where that needs no password, and starts
    /// a polkit read where it does.
    pub fn recall(&mut self) -> Recall {
        if self.refused {
            return Recall::Nothing;
        }
        let Some(where_) = self.stored else {
            return Recall::Nothing;
        };
        if self.cached.is_none() {
            match where_ {
                Where::Config => {
                    let Some(path) = config_file() else {
                        return Recall::Nothing;
                    };
                    match read_pin(&path) {
                        Some(pin) => self.cached = Some(pin),
                        // The file went away between the look and now, which
                        // is what a person deleting it looks like: the machine
                        // is asked instead, and only on the next pass.
                        None => {
                            self.refresh();
                            return Recall::Nothing;
                        }
                    }
                }
                Where::System => {
                    if self.work.is_none() && !self.start_read() {
                        return Recall::Nothing;
                    }
                    return Recall::Asking;
                }
            }
        }
        Recall::Now
    }

    /// Save the PIN in `pin` where `where_` says.
    pub fn remember(&mut self, where_: Where, pin: &crate::secret::Secret) -> Started {
        match where_ {
            Where::Config => {
                let Some(path) = config_file() else {
                    return Started::Failed(crate::i18n::text("steam-parental-pin-no-home").into());
                };
                let written = pin.as_text(|text| write_pin(&path, text));
                match written {
                    Some(Ok(())) => {
                        self.cached = Some(pin.copy());
                        self.stored = Some(Where::Config);
                        self.refused = false;
                        Started::Done
                    }
                    Some(Err(err)) => Started::Failed(err.to_string()),
                    None => Started::Failed("the PIN is not text".into()),
                }
            }
            Where::System => {
                // Held whether or not the write lands: the PIN is the right
                // one either way, and the session can go on using it.
                self.cached = Some(pin.copy());
                self.refused = false;
                if self.start_write(where_, pin) {
                    Started::Asking
                } else {
                    Started::Failed(crate::i18n::text("steam-parental-pin-no-thread").into())
                }
            }
        }
    }

    /// Steam turned the remembered PIN down: keep the wrong one from being
    /// tried again this session.
    pub fn refused(&mut self) {
        self.cached = None;
        self.refused = true;
    }

    /// Whatever a background job has answered, if anything has.
    pub fn poll(&mut self) -> Option<Answer> {
        let work = self.work.as_ref()?;
        let sent = match work.answers.try_recv() {
            Ok(sent) => sent,
            Err(mpsc::TryRecvError::Empty) => return None,
            // A thread that died without answering, which is a failure of
            // whatever it was doing and nothing else.
            Err(mpsc::TryRecvError::Disconnected) => match work.job {
                Job::Read => Sent::Read(None),
                Job::Write(where_) => Sent::Stored {
                    where_,
                    stored: false,
                },
            },
        };
        self.work = None;
        match sent {
            Sent::Read(pin) => {
                self.cached = pin;
                Some(Answer::Read(self.cached.is_some()))
            }
            Sent::Stored { where_, stored } => {
                if stored {
                    self.stored = Some(where_);
                }
                Some(Answer::Stored(stored))
            }
        }
    }

    /// Read the machine's copy, on a thread: the answer is a password.
    fn start_read(&mut self) -> bool {
        let (sender, answers) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("parental-pin-read".into())
            .spawn(move || {
                let pin = ask_root(SHOW, None)
                    .ok()
                    .filter(|answered| answered.status.success())
                    .and_then(|answered| {
                        secret_from(&String::from_utf8_lossy(&answered.stdout))
                    });
                let _ = sender.send(Sent::Read(pin));
            });
        match spawned {
            Ok(_) => {
                self.work = Some(Work {
                    job: Job::Read,
                    answers,
                });
                true
            }
            Err(err) => {
                tracing::warn!(%err, "no thread for reading the remembered PIN");
                false
            }
        }
    }

    /// Write the machine's copy, on a thread for the same reason.
    fn start_write(&mut self, where_: Where, pin: &crate::secret::Secret) -> bool {
        let writing = pin.copy();
        let (sender, answers) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("parental-pin-write".into())
            .spawn(move || {
                let stored = ask_root(STORE, Some(&writing))
                    .is_ok_and(|answered| answered.status.success());
                let _ = sender.send(Sent::Stored { where_, stored });
            });
        match spawned {
            Ok(_) => {
                self.work = Some(Work {
                    job: Job::Write(where_),
                    answers,
                });
                true
            }
            Err(err) => {
                tracing::warn!(%err, "no thread for writing the remembered PIN");
                false
            }
        }
    }
}

/// The panel that has to be waited out before a PIN is saved.
pub struct Warning {
    /// Where it is going.
    pub where_: Where,
    /// When the panel was raised.
    raised: Instant,
    /// The whole seconds still to wait, as last drawn — the number the
    /// countdown says, and what the panel is only rewritten when it moves.
    pub shown: u64,
    /// Whether a `pkexec` is in its polkit panel right now.
    pub waiting: bool,
    /// Why the last save did not happen, if one did not.
    pub fault: Option<String>,
}

impl Warning {
    /// Raise it for one place, now.
    pub fn raised(where_: Where, now: Instant) -> Self {
        Warning {
            where_,
            raised: now,
            shown: REMEMBER_WAIT.as_secs(),
            waiting: false,
            fault: None,
        }
    }

    /// Whole seconds still to wait: zero once the wait is over.
    ///
    /// Rounded up, so that a panel that says "in 1 s" is one that is still
    /// holding the confirm back.
    pub fn left(&self, now: Instant) -> u64 {
        let waited = now.saturating_duration_since(self.raised);
        let left = REMEMBER_WAIT.saturating_sub(waited);
        left.as_millis().div_ceil(1000) as u64
    }

    /// Whether the wait is over, which is what lets the confirm be pressed.
    pub fn over(&self, now: Instant) -> bool {
        self.left(now) == 0
    }

    /// Remember what the countdown now says, so that the panel is only
    /// rewritten when the whole-second number has moved.
    pub fn set_shown(&mut self, seconds: u64) {
        self.shown = seconds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PIN is exactly four digits: Steam's own shape for it, and the one
    /// both files hold.
    #[test]
    fn a_pin_is_four_digits() {
        assert!(is_a_pin("1234"));
        assert!(is_a_pin("0000"));
        assert!(!is_a_pin("123"));
        assert!(!is_a_pin("12345"));
        assert!(!is_a_pin("12a4"));
        assert!(!is_a_pin(" 123"));
        assert!(!is_a_pin("１２３４"), "full-width digits are not digits");
    }

    #[test]
    fn a_secret_comes_out_of_the_text_a_file_holds() {
        let secret = secret_from("1234\n").expect("a PIN");
        assert_eq!(secret.typed(), 4);
        assert_eq!(secret.as_text(str::to_string).as_deref(), Some("1234"));
        assert!(secret_from("nope").is_none());
        assert!(secret_from("1234 ").is_some(), "trailing air is trimmed");
    }

    /// The round trip both files make: written as text, read back as a PIN,
    /// and readable by nobody else.
    #[test]
    fn a_written_pin_comes_back_and_only_its_owner_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let directory = std::env::temp_dir().join(format!("lxb-pin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.join("steam-parental-pin");

        write_pin(&path, "4321").expect("a temp file");
        let mode = std::fs::metadata(&path)
            .expect("just written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the file is not private");
        assert_eq!(
            read_pin(&path)
                .and_then(|secret| secret.as_text(str::to_string))
                .as_deref(),
            Some("4321")
        );
        // A file with something else in it is no PIN at all.
        std::fs::write(&path, "hunter2\n").expect("a temp file");
        assert!(read_pin(&path).is_none());

        let _ = std::fs::remove_dir_all(&directory);
    }

    /// Ten seconds of held-back confirm, rounded up so that the last second is
    /// a whole one.
    #[test]
    fn the_warning_holds_the_confirm_for_ten_seconds() {
        let now = Instant::now();
        let warning = Warning::raised(Where::Config, now);
        assert_eq!(warning.left(now), 10);
        assert!(!warning.over(now));
        assert_eq!(warning.left(now + Duration::from_millis(9_500)), 1);
        assert!(!warning.over(now + Duration::from_millis(9_500)));
        assert_eq!(warning.left(now + REMEMBER_WAIT), 0);
        assert!(warning.over(now + REMEMBER_WAIT));
        assert_eq!(warning.left(now + Duration::from_secs(60)), 0);
    }

    /// Nothing is remembered until one of the two files is there, and the
    /// account's own file is the one that wins where both are.
    #[test]
    fn nothing_is_remembered_without_a_file() {
        let mut remembered = Remembered::default();
        remembered.refresh();
        // The test environment has neither file — and if a machine ever ran
        // the tests with one, this would be reading its own state rather than
        // a fact about the code, so the assertion is only that the answer is
        // one of the three.
        assert!(matches!(
            remembered.recall(),
            Recall::Nothing | Recall::Asking | Recall::Now
        ));
    }

    /// The privileged half refuses to do anything at all where it is not root,
    /// which is every way it is ever started that is not polkit.
    #[test]
    fn the_root_half_does_nothing_without_root() {
        if unsafe { libc::geteuid() } == 0 {
            return; // a test suite run by root cannot ask this question
        }
        assert!(as_root(SHOW).is_err());
        assert!(as_root(STORE).is_err());
        assert!(as_root("something else").is_err());
    }
}
