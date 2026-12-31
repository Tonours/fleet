//! LaunchAgents: the plist, what an installed one says, and `launchctl` output.

use super::manager::{Definition, EXIT_TIMEOUT_SECS, Loaded, daemon_bin};
use std::path::Path;

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn string(value: &str) -> String {
    format!("<string>{}</string>", xml(value))
}

pub fn render_plist(input: &Definition<'_>) -> String {
    let log = input.log.to_string_lossy();
    let working_dir = input.working_dir.to_string_lossy();
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_string(),
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">".to_string(),
        "<plist version=\"1.0\">".to_string(),
        "<dict>".to_string(),
        format!("  <key>Label</key>{}", string(input.label)),
        "  <key>ProgramArguments</key>".to_string(),
        "  <array>".to_string(),
        format!("    {}", string(&daemon_bin(input.root))),
        "  </array>".to_string(),
        format!("  <key>WorkingDirectory</key>{}", string(&working_dir)),
        "  <key>EnvironmentVariables</key>".to_string(),
        "  <dict>".to_string(),
    ];
    lines.extend(
        input
            .env
            .iter()
            .map(|(name, value)| format!("    <key>{}</key>{}", xml(name), string(value))),
    );
    lines.extend([
        "  </dict>".to_string(),
        "  <key>ProcessType</key><string>Interactive</string>".to_string(),
        "  <key>RunAtLoad</key><true/>".to_string(),
        "  <key>KeepAlive</key><true/>".to_string(),
        format!("  <key>ExitTimeOut</key><integer>{EXIT_TIMEOUT_SECS}</integer>"),
        format!("  <key>StandardOutPath</key>{}", string(&log)),
        format!("  <key>StandardErrorPath</key>{}", string(&log)),
        "</dict>".to_string(),
        "</plist>".to_string(),
        String::new(),
    ]);
    lines.join("\n")
}

/// The pid of the first `\tpid = <digits>` line of `launchctl print`.
pub(super) fn printed_pid(printed: &str) -> Option<u64> {
    printed
        .split(['\n', '\r'])
        .find_map(|line| line.strip_prefix("\tpid = "))
        .and_then(|digits| {
            (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.parse().ok())
                .flatten()
        })
}

/// The state in what `launchctl print` answered.
pub(super) fn state(printed: Result<String, String>) -> Result<Loaded, String> {
    match printed {
        Ok(printed) => Ok(Loaded {
            loaded: true,
            pid: printed_pid(&printed),
            disabled: false,
        }),
        Err(error) if error.contains("Could not find service") => Ok(Loaded {
            loaded: false,
            pid: None,
            disabled: false,
        }),
        Err(error) => Err(error),
    }
}

/// The value of `name` in the environment `launchctl print` shows.
pub(super) fn job_environment<'a>(printed: &'a str, name: &str) -> Option<&'a str> {
    let (_, body) = printed.split_once("\n\tenvironment = {\n")?;
    let (environment, _) = body.split_once("\n\t}")?;
    environment
        .lines()
        .filter_map(|line| line.trim_start().split_once(" => "))
        .find_map(|(key, value)| (key == name).then_some(value))
}

/// The executable a plist starts.
pub(super) fn program(plist: &str) -> Option<String> {
    let plist = plist::Value::from_reader_xml(plist.as_bytes()).ok()?;
    let dict = plist.as_dictionary()?;
    dict.get("Program")
        .or_else(|| {
            dict.get("ProgramArguments")
                .and_then(plist::Value::as_array)
                .and_then(|arguments| arguments.first())
        })?
        .as_string()
        .map(str::to_owned)
}

pub(super) fn search_path(plist: &str) -> Option<String> {
    let plist = plist::Value::from_reader_xml(plist.as_bytes()).ok()?;
    let env = plist.as_dictionary()?.get("EnvironmentVariables")?;
    Some(env.as_dictionary()?.get("PATH")?.as_string()?.to_owned())
}

pub(super) fn uses_daemon(plist: &str, root: &Path) -> bool {
    plist.contains(&string(&daemon_bin(root)))
}

pub(super) fn valid_agent_plist(text: &str, label: &str) -> bool {
    // The plist value reader can finish before reading the closing XML wrapper.
    let has_closing_tag = text
        .match_indices("</plist")
        .any(|(start, prefix)| text[start + prefix.len()..].trim_start().starts_with('>'));
    if !has_closing_tag {
        return false;
    }
    let mut events = plist::stream::XmlReader::new(text.as_bytes());
    let Ok(plist::Value::Dictionary(dict)) = plist::Value::from_events(&mut events) else {
        return false;
    };
    if events.next().is_some() || dict.get("Label").and_then(plist::Value::as_string) != Some(label)
    {
        return false;
    }
    let arguments = match dict.get("ProgramArguments") {
        Some(plist::Value::Array(args)) if args.iter().all(|arg| arg.as_string().is_some()) => {
            args.first().and_then(plist::Value::as_string)
        }
        Some(_) => return false,
        None => None,
    };
    let program = match dict.get("Program") {
        Some(value) => value.as_string(),
        None => arguments,
    };
    program.is_some_and(|path| !path.is_empty())
}
