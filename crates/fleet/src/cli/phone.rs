//! `fleet phone`: the host's end of the link with a phone (`docs/spec/phone-link.md`). The owner pairs, lists and
//! revokes. sshd runs the two other commands for the keys of a phone.

mod attachments;
mod bridge;
mod class;
mod lines;
mod pair;
mod state;

use super::run::Output;
use crate::errno::fs_message;
use crate::paths::{absolute, socket_path};
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub(super) enum Command {
    /// With the path of the `fleet` command that sshd runs.
    Pair(String),
    List,
    Revoke(String),
    Enroll(String),
    Bridge(String, Key),
}

/// The keys that Fleet lets in, one line of `authorized_keys` each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Everyday,
    Decision,
    Enrolling,
}

impl Key {
    pub(super) fn named(name: &str) -> Option<Self> {
        [Self::Everyday, Self::Decision, Self::Enrolling]
            .into_iter()
            .find(|key| key.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Everyday => "everyday",
            Self::Decision => "decision",
            Self::Enrolling => "enrolling",
        }
    }

    /// What sshd runs for this key, after the path of `fleet`.
    fn command(self, id: &str) -> String {
        match self {
            Self::Enrolling => format!("phone enroll --pairing {id}"),
            Self::Everyday | Self::Decision => {
                format!("phone bridge --phone {id} --key {}", self.name())
            }
        }
    }
}

/// An id goes in lines and in file names, so it has one shape.
pub(super) fn is_id(text: &str) -> bool {
    text.len() == 12
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

struct Places {
    socket: PathBuf,
    data: PathBuf,
    ssh: PathBuf,
}

impl Places {
    fn of(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let home = env("HOME")
            .filter(|home| !home.is_empty())
            .ok_or("HOME is not set")?;
        let socket = absolute(socket_path(env));
        Ok(Self {
            data: socket.parent().unwrap_or(Path::new("/")).to_path_buf(),
            ssh: Path::new(&home).join(".ssh"),
            socket,
        })
    }

    /// The pairings under way and the open connections. Its lock covers every write of the link.
    fn folder(&self) -> PathBuf {
        self.data.join("phone")
    }

    fn pairing(&self, id: &str) -> PathBuf {
        self.folder().join(format!("{id}.sock"))
    }

    fn lock(&self) -> Result<File, String> {
        let folder = self.folder();
        private_dir(&folder)
            .and_then(|()| File::open(&folder))
            .and_then(|held| held.lock().map(|()| held))
            .map_err(|error| fs_message(&error, "lock", &folder.to_string_lossy()))
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// Puts `bytes` in the place of `path` in one step, once they are on the disk and `ready` agrees.
fn replace(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    let draft = folder.join(format!(".fleet-{}", std::process::id()));
    let failed =
        |call: &'static str| move |error| fs_message(&error, call, &path.to_string_lossy());
    let write = || {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&draft)?;
        file.write_all(bytes)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()
    };
    let _ = fs::remove_file(&draft);
    let done = write()
        .map_err(failed("write"))
        .and_then(|()| ready())
        .and_then(|()| fs::rename(&draft, path).map_err(failed("rename")))
        .and_then(|()| {
            File::open(folder)
                .and_then(|folder| folder.sync_all())
                .map_err(failed("sync"))
        });
    if done.is_err() {
        let _ = fs::remove_file(&draft);
    }
    done
}

pub(super) fn run(
    command: Command,
    env: &dyn Fn(&str) -> Option<String>,
    output: &mut dyn Output,
) -> i32 {
    let done = Places::of(env).and_then(|places| match command {
        Command::Pair(fleet) => pair::pair(&places, &fleet, output),
        Command::List => state::phones(&places).map(|phones| list(&phones)),
        Command::Revoke(id) => revoke(&places, &id),
        Command::Enroll(id) => pair::enroll(&places, &id),
        Command::Bridge(id, key) => {
            bridge::run(&places, &id, key, env("SSH_ORIGINAL_COMMAND").as_deref())
        }
    });
    match done {
        Ok(text) => {
            output.stdout(&text);
            0
        }
        Err(why) => {
            output.stderr(&format!("fleet: {why}\n"));
            1
        }
    }
}

fn list(phones: &[state::Phone]) -> String {
    if phones.is_empty() {
        return "no phone is paired\n".into();
    }
    phones
        .iter()
        .map(|phone| {
            let day = phone.at.get(..10).unwrap_or(&phone.at);
            let revoked = match phone.state {
                state::State::Paired => "",
                state::State::Revoked => " (revoked)",
            };
            format!("{}  {day}  {}{revoked}\n", phone.id, phone.name)
        })
        .collect()
}

/// The state is first: from then on, a line or a connection that stays opens nothing.
fn revoke(places: &Places, id: &str) -> Result<String, String> {
    let held = places.lock()?;
    let mut phones = state::phones(places)?;
    let phone = phones
        .iter_mut()
        .find(|phone| phone.id == id)
        .ok_or_else(|| format!("unknown phone {id}; `fleet phone list` lists them"))?;
    phone.state = state::State::Revoked;
    let name = phone.name.clone();
    state::keep(places, &phones)?;
    let removed = lines::edit(&places.ssh, |old| {
        Ok(lines::without(old, |mark| mark.id == id))
    });
    drop(held);
    state::cut(places, id);
    removed.map_err(|why| format!("{name} is revoked, but its lines are still there: {why}"))?;
    Ok(format!("{name} is revoked\n"))
}

#[cfg(test)]
mod tests {
    use super::lines::{Mark, line};
    use super::state::{Phone, State};
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use std::os::unix::fs::symlink;

    pub(super) const ID: &str = "0123456789ab";

    /// A host with a home and a data folder of its own, which go away with the test.
    pub(super) fn host() -> (tempfile::TempDir, Places) {
        let dir = tempfile::tempdir().expect("folder");
        let root = dir.path().to_string_lossy().into_owned();
        let places = Places::of(&|name| match name {
            "HOME" => Some(root.clone()),
            "FLEET_DATA_DIR" => Some(format!("{root}/data")),
            _ => None,
        })
        .expect("places");
        private_dir(&places.data).expect("data folder");
        (dir, places)
    }

    /// `bytes` as the owner's `authorized_keys`.
    pub(super) fn own(places: &Places, bytes: &[u8]) -> PathBuf {
        private_dir(&places.ssh).expect(".ssh");
        let path = places.ssh.join("authorized_keys");
        fs::write(&path, bytes).expect("authorized_keys");
        path
    }

    /// A key as a phone sends it. No private key goes with it.
    pub(super) fn phone_key(fill: u8) -> String {
        let point = [&[4][..], &[fill; 64]].concat();
        let blob = [&b"ecdsa-sha2-nistp256"[..], b"nistp256", &point]
            .map(|part| [&(part.len() as u32).to_be_bytes(), part].concat())
            .concat();
        format!("ecdsa-sha2-nistp256 {}", STANDARD.encode(blob))
    }

    fn desktop_path(file: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/desktop")
            .join(file)
    }

    /// A source of Fleet Desktop, the client that a phone runs.
    pub(super) fn desktop(file: &str) -> String {
        let path = desktop_path(file);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    /// All the Rust sources of its client, without their tests.
    pub(super) fn desktop_sources() -> String {
        fs::read_dir(desktop_path("src-tauri/src"))
            .expect("sources")
            .map(|file| {
                file.expect("source")
                    .file_name()
                    .into_string()
                    .expect("name")
            })
            .filter(|name| name.ends_with(".rs"))
            .map(|name| {
                let source = desktop(&format!("src-tauri/src/{name}"));
                source
                    .split("\nmod tests {")
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn a_revoked_phone_loses_its_lines_and_nothing_else_moves() {
        const OTHER: &str = "ba9876543210";
        let (_dir, places) = host();
        let phone = |id: &str, name: &str, day: &str| Phone {
            id: id.into(),
            name: name.into(),
            state: State::Paired,
            at: format!("{day}T03:04:05.000Z"),
        };
        assert_eq!(list(&[]), "no phone is paired\n");
        let phones = [
            phone(ID, "Pixel 9", "2026-01-02"),
            phone(OTHER, "Tab", "2026-01-03"),
        ];
        state::keep(&places, &phones).expect("phones");
        let of = |id, key, fill| {
            line(
                "/opt/fleet",
                &Mark {
                    id,
                    key,
                    until: None,
                },
                &phone_key(fill),
            )
        };
        let gone = [of(ID, Key::Everyday, 1), of(ID, Key::Decision, 2)];
        let rest = [
            "# mine\n".to_string(),
            of(OTHER, Key::Everyday, 3),
            of(OTHER, Key::Decision, 4),
            "ssh-ed25519 AAAA me@desk".into(),
        ];
        let [mine, everyday, decision, last] = rest.clone();
        let file = own(
            &places,
            [&gone[0], &mine, &everyday, &gone[1], &decision, &last]
                .map(String::as_str)
                .concat()
                .as_bytes(),
        );
        assert_eq!(revoke(&places, ID).as_deref(), Ok("Pixel 9 is revoked\n"));
        assert_eq!(fs::read_to_string(&file).expect("file"), rest.concat());
        assert!(!state::is_paired(&places, ID));
        assert!(state::is_paired(&places, OTHER));
        assert_eq!(
            list(&state::phones(&places).expect("phones")),
            "0123456789ab  2026-01-02  Pixel 9 (revoked)\nba9876543210  2026-01-03  Tab\n"
        );
        assert!(revoke(&places, ID).is_ok(), "a second time does no harm");
        assert!(revoke(&places, "000000000000").is_err());
    }

    #[test]
    fn a_phone_is_revoked_even_when_its_lines_stay() {
        let (dir, places) = host();
        let phone = Phone {
            id: ID.into(),
            name: "Pixel 9".into(),
            state: State::Paired,
            at: String::new(),
        };
        state::keep(&places, &[phone]).expect("phones");
        let mark = Mark {
            id: ID,
            key: Key::Everyday,
            until: None,
        };
        let kept = line("/opt/fleet", &mark, &phone_key(1));
        let elsewhere = dir.path().join("elsewhere");
        fs::write(&elsewhere, &kept).expect("file");
        private_dir(&places.ssh).expect(".ssh");
        symlink(&elsewhere, places.ssh.join("authorized_keys")).expect("link");
        let why = revoke(&places, ID).expect_err("a link");
        assert!(
            why.starts_with("Pixel 9 is revoked, but its lines are still there"),
            "{why}"
        );
        assert!(!state::is_paired(&places, ID));
        assert_eq!(fs::read_to_string(&elsewhere).expect("file"), kept);
    }

    #[test]
    fn an_id_has_one_shape() {
        assert!(is_id(ID));
        for id in [
            "",
            "0123456789a",
            "0123456789abc",
            "0123456789AB",
            "../../../../",
            "0123456789a\n",
        ] {
            assert!(!is_id(id), "{id}");
        }
    }
}
