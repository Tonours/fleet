//! systemd user units: the unit file, what an installed one says, and
//! `systemctl show` output.

use super::manager::{Definition, EXIT_TIMEOUT_SECS, daemon_bin};
use std::path::{Path, PathBuf};

/// launchd's own delay between two starts.
const RESTART_SECS: u32 = 10;

/// What follows a daemon's label in the one of its watchdog.
pub(super) const WATCHDOG: &str = ".watchdog";

pub(super) fn unit_name(label: &str) -> String {
    format!("{label}.service")
}

/// The longest name systemd takes for a unit.
const NAME_MAX: usize = 255;

/// Whether `label` names one unit, and not the watchdog of another label.
/// systemctl takes a `*` as every unit that matches, and a leading `-` as an
/// option.
pub(super) fn is_label(label: &str) -> bool {
    label.starts_with(|first: char| first.is_ascii_alphanumeric())
        && label
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || ".-_".contains(char))
        && !label.ends_with(WATCHDOG)
        && unit_name(label).len() + WATCHDOG.len() <= NAME_MAX
}

/// `value` where systemd expands `%` and a control character would end the line.
fn literal(value: &str) -> Result<String, String> {
    if value.contains(char::is_control) {
        return Err(format!(
            "a systemd unit cannot hold the control character in {value:?}"
        ));
    }
    Ok(value.replace('%', "%%"))
}

/// systemd refuses these in the path of an executable, quoted or not, and
/// expands `$` in it.
fn executable(path: &str) -> Result<String, String> {
    if path.contains(['\'', '"', '\\', '$', '*', '?', '[']) {
        return Err(format!("systemd cannot start an executable named {path:?}"));
    }
    Ok(format!("\"{}\"", literal(path)?))
}

fn variable(name: &str, value: &str) -> Result<String, String> {
    let value = literal(value)?.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("Environment=\"{name}={value}\"\n"))
}

pub(super) struct Service<'a> {
    pub(super) description: &'a str,
    /// The executable and its plain arguments.
    pub(super) binary: &'a str,
    pub(super) argument: Option<&'a str>,
    /// Lines of the `[Service]` section that only this service has.
    pub(super) extra: &'a str,
    pub(super) log: &'a Path,
    pub(super) env: &'a [(String, String)],
}

pub(super) fn render_service(service: &Service<'_>) -> Result<String, String> {
    let argument = service
        .argument
        .map(|argument| format!(" {argument}"))
        .unwrap_or_default();
    let env = service
        .env
        .iter()
        .map(|(name, value)| variable(name, value))
        .collect::<Result<String, _>>()?;
    Ok(format!(
        "[Unit]\n\
         Description={description}\n\
         StartLimitIntervalSec=0\n\
         \n\
         [Service]\n\
         Type=exec\n\
         ExecStart={binary}{argument}\n\
         {env}\
         Restart=always\n\
         RestartSec={RESTART_SECS}\n\
         TimeoutStopSec={EXIT_TIMEOUT_SECS}\n\
         {extra}\
         StandardOutput=append:{log}\n\
         StandardError=append:{log}\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        description = service.description,
        binary = executable(service.binary)?,
        extra = service.extra,
        log = literal(&service.log.to_string_lossy())?,
    ))
}

/// The daemon's unit. Panes outlive a restart (`KillMode`), and a pane that runs
/// out of memory does not take the daemon with it (`OOMPolicy`).
pub fn render_unit(input: &Definition<'_>) -> Result<String, String> {
    let directory = literal(&input.working_dir.to_string_lossy())?;
    render_service(&Service {
        description: "Fleet daemon",
        binary: &daemon_bin(input.root),
        argument: None,
        extra: &format!("WorkingDirectory={directory}/\nKillMode=process\nOOMPolicy=continue\n"),
        log: input.log,
        env: input.env,
    })
}

/// The words of a line, as systemd quotes them in a unit and in `show`.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(char) = chars.next() {
        match char {
            '"' | '\'' if quote.is_none_or(|open| open == char) => {
                quote = quote.xor(Some(char));
                word.get_or_insert_default();
            }
            '\\' => word.get_or_insert_default().extend(chars.next()),
            char if char.is_ascii_whitespace() && quote.is_none() => words.extend(word.take()),
            char => word.get_or_insert_default().push(char),
        }
    }
    words.extend(word);
    words
}

fn settings<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter_map(move |(key, value)| (key.trim() == name).then_some(value))
}

/// The lines of `[Service]` as systemd reads them: comments go first, even
/// between two lines that continue each other. A line goes on when it ends with
/// a backslash that no other one escapes.
fn service_lines(unit: &str) -> String {
    let mut joined = String::new();
    for line in unit
        .lines()
        .filter(|line| !line.trim_start().starts_with(['#', ';']))
    {
        let escapes = line.len() - line.trim_end_matches('\\').len();
        let (kept, end) = if escapes % 2 == 1 {
            (&line[..line.len() - 1], ' ')
        } else {
            (line, '\n')
        };
        joined.push_str(kept);
        joined.push(end);
    }
    let mut section = "";
    let service: Vec<&str> = joined
        .lines()
        .filter(|line| {
            let line = line.trim();
            if line.starts_with('[') {
                section = line;
            }
            section == "[Service]"
        })
        .collect();
    service.join("\n")
}

/// The commands a unit runs, each as its words without the signs that say how
/// to run it; an empty `ExecStart` drops the ones before it.
pub(crate) fn commands(unit: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    for value in settings(&service_lines(unit), "ExecStart") {
        let mut command: Vec<String> = words(value)
            .iter()
            .map(|word| word.replace("%%", "%"))
            .collect();
        match command.first_mut() {
            None => commands.clear(),
            Some(program) => {
                *program = program.trim_start_matches(['-', ':', '+', '!']).to_string();
                commands.push(command);
            }
        }
    }
    commands
}

/// The executable a unit starts.
pub(super) fn program(unit: &str) -> Option<String> {
    let command = words(settings(unit, "ExecStart").next()?);
    Some(command.first()?.replace("%%", "%"))
}

pub(super) fn search_path(unit: &str) -> Option<String> {
    settings(unit, "Environment")
        .flat_map(words)
        .find_map(|variable| variable.strip_prefix("PATH=").map(str::to_owned))
        .map(|path| path.replace("%%", "%"))
}

pub(super) fn uses_daemon(unit: &str, root: &Path) -> bool {
    program(unit).is_some_and(|program| program == daemon_bin(root))
}

/// Whether systemd could start this unit again: a cut file has no `[Install]`.
pub(super) fn is_valid(unit: &str) -> bool {
    unit.lines().any(|line| line == "[Service]")
        && unit.lines().any(|line| line == "[Install]")
        && program(unit).is_some_and(|program| program.starts_with('/'))
}

/// Whether `systemctl show -p UnitPath` lists `folder`.
pub(super) fn reads_units_from(shown: &str, folder: &Path) -> bool {
    settings(shown, "UnitPath")
        .flat_map(words)
        .any(|listed| Path::new(&listed) == folder)
}

/// The variable that both of Fleet's units carry.
fn names(variable: &str, label: &str) -> bool {
    variable.strip_prefix("FLEET_SERVICE_LABEL=") == Some(label)
}

/// Whether Fleet wrote this unit for `label`.
pub(super) fn is_fleets(unit: &str, label: &str) -> bool {
    unit.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "Environment")
        .flat_map(|(_, value)| words(value))
        .any(|variable| names(&variable, label))
}

/// The first file in `systemctl show -p FragmentPath` of the units of `files`
/// that is not theirs: one of the system, or the unit a link gives another name.
pub(super) fn other_definition<'a>(shown: &'a str, files: &[PathBuf]) -> Option<&'a str> {
    settings(shown, "FragmentPath")
        .zip(files)
        .find(|(found, own)| !found.is_empty() && Path::new(found) != own.as_path())
        .map(|(found, _)| found)
}

/// `systemctl show -p ActiveState,MainPID,UnitFileState,Environment`.
pub(super) struct Shown {
    active: String,
    pub(super) pid: Option<u64>,
    /// Installed, but not to start with the user's session.
    pub(super) disabled: bool,
    environment: Vec<String>,
}

impl Shown {
    pub(super) fn parse(shown: &str) -> Option<Self> {
        let pid: u64 = settings(shown, "MainPID").next()?.parse().ok()?;
        Some(Self {
            active: settings(shown, "ActiveState").next()?.to_owned(),
            pid: (pid != 0).then_some(pid),
            disabled: settings(shown, "UnitFileState").any(|state| state == "disabled"),
            environment: settings(shown, "Environment").flat_map(words).collect(),
        })
    }

    /// Whether what runs was started from a unit Fleet wrote for `label`.
    pub(super) fn is_fleets(&self, label: &str) -> bool {
        self.environment
            .iter()
            .any(|variable| names(variable, label))
    }

    /// Neither running nor about to: a unit that waits for its next start is up.
    pub(super) fn is_down(&self) -> bool {
        self.active == "inactive" || self.active == "failed"
    }

    pub(super) fn uses_folders(&self, config: &Path, data: &Path) -> bool {
        let folder = |name: &str| {
            self.environment
                .iter()
                .find_map(|variable| variable.strip_prefix(name)?.strip_prefix('='))
                .map(Path::new)
        };
        folder("FLEET_CONFIG_DIR") == Some(config) && folder("FLEET_DATA_DIR") == Some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWKWARD: &str = "/a b/%h/${HOME}/\"q\"/back\\slash/é";

    #[test]
    fn a_unit_gives_back_the_program_and_the_path_it_was_written_with() {
        let env = [("PATH".to_string(), AWKWARD.to_string())];
        let root = Path::new("/opt/fleet 100%");
        let data = Path::new("/var/lib/fleet data");
        let unit = render_unit(&Definition {
            label: "x",
            root,
            working_dir: data,
            log: Path::new("/l"),
            env: &env,
        })
        .unwrap();
        assert!(unit.contains("ExecStart=\"/opt/fleet 100%%/bin/fleet-daemon\"\n"));
        assert!(unit.contains("WorkingDirectory=/var/lib/fleet data/\n"));
        assert!(unit.contains("Environment=\"PATH=/a b/%%h/${HOME}/\\\"q\\\"/back\\\\slash/é\"\n"));
        assert!(is_valid(&unit));
        assert!(uses_daemon(&unit, root));
        assert!(!uses_daemon(&unit, Path::new("/opt/fleet")));
        assert_eq!(search_path(&unit).as_deref(), Some(AWKWARD));
    }

    #[test]
    fn a_unit_is_refused_where_systemd_would_read_another_one() {
        let render = |binary: &str, log: &str, value: &str| {
            render_service(&Service {
                description: "x",
                binary,
                argument: None,
                extra: "",
                log: Path::new(log),
                env: &[("A".to_string(), value.to_string())],
            })
        };
        assert!(render("/b", "/l", "v").is_ok());
        for binary in [
            "/a*b", "/a?b", "/a[b", "/a'b", "/a\"b", "/a\\b", "/$HOME/b", "/a\nb",
        ] {
            assert!(render(binary, "/l", "v").is_err(), "{binary:?}");
        }
        assert!(render("/b", "/l\nUser=root", "v").is_err());
        assert!(render("/b", "/l", "v\nUser=root").is_err());
    }

    #[test]
    fn a_label_names_one_unit_only() {
        for label in ["com.tonours.fleet", "fleet-try_2"] {
            assert!(is_label(label), "{label:?}");
        }
        for label in [
            "", "fleet-*", "fleet?", "[a-z]", "-H", "a b", "a/b", "a@b", "é",
        ] {
            assert!(!is_label(label), "{label:?}");
        }
        assert!(is_label(&"a".repeat(238)));
        assert!(!is_label(&"a".repeat(239)));
    }

    #[test]
    fn show_tells_a_stopped_unit_from_one_that_waits_for_its_next_start() {
        let shown = |active: &str, pid: &str| {
            Shown::parse(&format!(
                "MainPID={pid}\nEnvironment=A=x\u{a0}y \"FLEET_CONFIG_DIR=/a \\\"q\\\" \\$HOME\" FLEET_DATA_DIR=/d\nActiveState={active}\n"
            ))
            .unwrap()
        };
        let running = shown("active", "42");
        assert_eq!(running.pid, Some(42));
        assert_eq!(running.environment[0], "A=x\u{a0}y");
        assert!(!running.is_down());
        let config = Path::new("/a \"q\" $HOME");
        assert!(running.uses_folders(config, Path::new("/d")));
        assert!(!running.uses_folders(config, Path::new("/other")));
        assert!(!running.uses_folders(Path::new("/other"), Path::new("/d")));

        let waiting = shown("activating", "0");
        assert_eq!(waiting.pid, None);
        assert!(!waiting.is_down());
        assert!(shown("failed", "0").is_down());
        assert!(shown("inactive", "0").is_down());
        for incomplete in [
            "",
            "ActiveState=active\n",
            "MainPID=1\n",
            "MainPID=x\nActiveState=active\n",
        ] {
            assert!(Shown::parse(incomplete).is_none(), "{incomplete:?}");
        }
    }
}
