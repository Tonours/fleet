//! The strict string-option subset of `node:util` `parseArgs` that the
//! scripts use (no positionals). Messages follow Node's first sentence.

use std::collections::HashMap;

/// Parse `argv` against the string options `names` (without dashes).
pub fn parse_string_options(
    argv: &[String],
    names: &[&str],
) -> Result<HashMap<String, String>, String> {
    let mut values = HashMap::new();
    let mut index = 0;
    while index < argv.len() {
        let arg = &argv[index];
        index += 1;
        let Some(body) = arg.strip_prefix("--") else {
            return Err(format!(
                "Unexpected argument '{arg}'. This command does not take positional arguments"
            ));
        };
        if body.is_empty() {
            if let Some(rest) = argv.get(index) {
                return Err(format!(
                    "Unexpected argument '{rest}'. This command does not take positional arguments"
                ));
            }
            break;
        }
        let (name, inline) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (body, None),
        };
        if !names.contains(&name) {
            return Err(format!("Unknown option '--{name}'"));
        }
        let value = match inline {
            Some(value) => value,
            None => match argv.get(index) {
                Some(next) if !next.starts_with('-') => {
                    index += 1;
                    next.clone()
                }
                Some(_) => {
                    return Err(format!(
                        "Option '--{name} <value>' argument is ambiguous. Did you forget to specify the option argument for '--{name}'? To specify an option argument starting with a dash use '--{name}=-XYZ'."
                    ));
                }
                None => return Err(format!("Option '--{name} <value>' argument missing")),
            },
        };
        values.insert(name.to_string(), value);
    }
    Ok(values)
}
