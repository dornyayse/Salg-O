//! What the command line can say, and what it outranks.
//!
//! Two things are worth saying at launch, and both already had an environment variable:
//! which database file to open and which steel_online to sync with. An environment
//! variable is right for the machine that is set up once and driven to a race. It is
//! wrong for the machine steel is *developed* on, where the answer differs between one
//! window and the next — and on Windows setting one means the system settings dialog and
//! a restart of the shell, which is why in practice it stayed on whatever it was
//! installed with.
//!
//! So: `steel --db race.redb --cloud https://steel.meshons.hu`, and two copies of the
//! application can be pointed at two deployments from two shortcuts.
//!
//! # What beats what
//!
//! The command line is the most explicit thing anybody says to this program, and it is
//! said last, so it wins — including over a deployment somebody chose inside the app,
//! which is otherwise the strongest of the three. It wins **for this run only**: the
//! stored choice is not overwritten and not forgotten, so the next launch without a flag
//! is back to whatever the machine was set to. Anything else would make a shortcut with a
//! flag on it quietly reconfigure the machine.
//!
//! No argument parser: two options and a `--help` do not justify a dependency, and the
//! whole of it is below and testable.

/// What was asked for on the command line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    /// The redb file to open, instead of this platform's application-data directory.
    pub db: Option<String>,
    /// The steel_online deployment to sync with, instead of `STEEL_CLOUD_URL` or a
    /// choice stored on this machine.
    pub cloud: Option<String>,
    /// The port to serve on, instead of `STEEL_APP_ADDR`'s or the default 1421.
    pub port: Option<u16>,
    /// `--help` was asked for, so the usage was printed and there is nothing to run.
    pub help: bool,
}

impl Args {
    /// Whether this launch is asking for a copy of its own, rather than *the* copy.
    ///
    /// Naming a database or a port is what makes a second copy a different program rather
    /// than the same one started twice: it opens its own file and answers on its own
    /// address, so nothing it does collides with the copy already running. A launch that
    /// says neither is the ordinary one — the icon, double-clicked — and there should only
    /// ever be one of those.
    pub fn wants_its_own_copy(&self) -> bool {
        self.db.is_some() || self.port.is_some()
    }
}

/// What `--help` prints. Also the documentation of the flags, so there is one copy.
pub const USAGE: &str = "\
steel — event timing that works without the internet

    steel [--db <file>] [--cloud <name|url>] [--port <n>]

    --db <file>     The database to open. Default: this platform's application-data
                    directory, or STEEL_APP_DB when that is set.
    --cloud <where> The deployment to sync with: the name of one this build offers —
                    Production, Development, or whatever STEEL_CLOUD_CHOICES lists — or
                    a URL. Default: STEEL_CLOUD_URL, or a deployment chosen inside the
                    app. Given here it wins for this run and changes nothing on the
                    machine.
    --port <n>      The port to serve the venue interface on. Default: STEEL_APP_ADDR's,
                    else 1421.
    -h, --help      This.

Several copies at once: give each one its own --db and its own --port, and they will
run side by side. A copy that names neither is the ordinary one, and a second of those
raises the window that is already open instead of starting again.
";

/// Parse the command line, or say what was wrong with it.
///
/// An unrecognised argument is *not* an error. A desktop application is started by a
/// shortcut, a file association or an operating system that has its own ideas about what
/// to append, and refusing to start over an argument nobody typed would be a window that
/// never opens with no way to find out why. A flag with its value missing **is** an
/// error, because carrying on would silently use the default the person was overriding.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut parsed = Args::default();
    // Skipping argv[0] is the caller's job in tests and ours in `run`; take what we are
    // given.
    let mut args = args.into_iter().peekable();

    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (arg.clone(), None),
        };
        // `--db value` and `--db=value` both, because both are what people type.
        let mut value = |what: &str| -> Result<String, String> {
            match inline.clone().or_else(|| args.next()) {
                Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
                _ => Err(format!("{what} needs a value, as in `{what} <value>`")),
            }
        };

        match name.as_str() {
            "--db" => parsed.db = Some(value("--db")?),
            "--cloud" => parsed.cloud = Some(value("--cloud")?),
            "--port" => {
                let given = value("--port")?;
                // Refused rather than ignored: somebody who typed a port meant to be
                // somewhere other than the default, and silently serving on 1421 is how
                // two copies end up fighting over one address.
                parsed.port = Some(given.parse().map_err(|_| {
                    format!("--port needs a number from 1 to 65535, not `{given}`")
                })?);
            }
            "-h" | "--help" => parsed.help = true,
            other => {
                tracing::debug!(argument = other, "ignoring an argument this build knows nothing about")
            }
        }
    }
    Ok(parsed)
}

/// The arguments this process was started with, parsed once.
pub fn current() -> &'static Args {
    static CURRENT: std::sync::OnceLock<Args> = std::sync::OnceLock::new();
    CURRENT.get_or_init(|| match parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(problem) => {
            // Said and then ignored. The alternative is a desktop application that
            // refuses to open a window, which on Windows means nothing appears at all
            // and the reason is in a console the person does not have.
            tracing::error!("{problem}");
            eprintln!("{problem}\n\n{USAGE}");
            Args::default()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_of(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn both_forms_of_giving_a_value_are_understood() {
        let spaced = parse_of(&["--db", "race.redb", "--cloud", "https://example.test"]).unwrap();
        let equals = parse_of(&["--db=race.redb", "--cloud=https://example.test"]).unwrap();
        assert_eq!(spaced, equals);
        assert_eq!(spaced.db.as_deref(), Some("race.redb"));
        assert_eq!(spaced.cloud.as_deref(), Some("https://example.test"));
        assert!(!spaced.help);
    }

    #[test]
    fn a_flag_without_its_value_is_refused() {
        // Carrying on would use the default the person was overriding — the wrong
        // database, or the wrong deployment, without a word about it.
        assert!(parse_of(&["--db"]).is_err());
        assert!(parse_of(&["--cloud"]).is_err());
        assert!(parse_of(&["--db", "  "]).is_err());
        // And the message says what to type.
        assert!(parse_of(&["--db"]).unwrap_err().contains("--db <value>"));
    }

    #[test]
    fn an_argument_nobody_typed_does_not_stop_the_application() {
        // A shortcut, a file association, or an operating system with its own ideas.
        let args = parse_of(&["-psn_0_12345", "--db", "race.redb", "C:\\somewhere\\file"]).unwrap();
        assert_eq!(args.db.as_deref(), Some("race.redb"));
    }

    #[test]
    fn help_is_asked_for_either_way() {
        assert!(parse_of(&["-h"]).unwrap().help);
        assert!(parse_of(&["--help"]).unwrap().help);
        // And it names both flags, since it is the only documentation of them.
        assert!(USAGE.contains("--db"));
        assert!(USAGE.contains("--cloud"));
    }

    #[test]
    fn nothing_on_the_command_line_asks_for_nothing() {
        assert_eq!(parse_of(&[]).unwrap(), Args::default());
    }

    #[test]
    fn a_port_is_a_number_or_it_is_a_mistake() {
        assert_eq!(parse_of(&["--port", "1499"]).unwrap().port, Some(1499));
        assert_eq!(parse_of(&["--port=1499"]).unwrap().port, Some(1499));
        // Refused rather than ignored: carrying on would serve on the default, which is
        // the address the copy already running is on.
        assert!(parse_of(&["--port", "half past two"]).is_err());
        assert!(parse_of(&["--port", "70000"]).is_err());
        assert!(parse_of(&["--port"]).is_err());
    }

    #[test]
    fn naming_a_database_or_a_port_is_asking_for_a_copy_of_your_own() {
        // The ordinary launch: the icon, double-clicked. A second of these is the same
        // program started twice and is answered by raising the window already open.
        assert!(!parse_of(&[]).unwrap().wants_its_own_copy());
        assert!(!parse_of(&["--cloud", "Development"]).unwrap().wants_its_own_copy());

        // Either flag is enough on its own, and both are the ordinary way to do it. A copy
        // with its own database collides over no file; with its own port, over no address.
        assert!(parse_of(&["--db", "race.redb"]).unwrap().wants_its_own_copy());
        assert!(parse_of(&["--port", "1499"]).unwrap().wants_its_own_copy());
        assert!(parse_of(&["--db", "a.redb", "--port", "1499"]).unwrap().wants_its_own_copy());
    }

    #[test]
    fn the_usage_says_how_to_run_two() {
        // The only documentation of it, so it has to carry the whole answer: both flags,
        // and that a copy naming neither is still the single one.
        assert!(USAGE.contains("--port"));
        assert!(USAGE.contains("Several copies at once"));
    }
}
