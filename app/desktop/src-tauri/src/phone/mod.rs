//! A phone reads both sources through the host it is paired with, over a
//! confined SSH key. The terms are in `docs/spec/phone-link.md`.
mod alerts;
mod decision;
mod link;
mod pairing;

pub use alerts::{Alerts, Firebase, alerts};
pub(crate) use decision::decision;
pub use pairing::{Pairing, pair_cancel, pair_start, pair_wait};

use crate::{Endpoint, Failure, Session, Target};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{BufReader, DuplexStream, split};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::Notify;
use tokio::task::block_in_place;
use tokio::time::timeout;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Everyday,
    Decision,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SignFailure {
    Locked,
    Canceled,
    Invalidated,
    Unavailable,
}

/// The keys of the phone, which never leave the place that made them.
pub trait Keys: Send + Sync {
    /// The public point, SEC1 uncompressed: 65 bytes.
    fn public(&self, key: Key) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>>;
    /// An ASN.1 DER ECDSA signature over SHA-256 of `data`. `reason` is shown with the fingerprint.
    fn sign(
        &self,
        key: Key,
        data: Vec<u8>,
        reason: String,
    ) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>>;
}

/// The host this phone is paired with, and the id it knows the phone by.
#[derive(Clone, Debug, PartialEq)]
pub struct Host {
    pub name: String,
    pub phone: String,
}

/// Where a host is, and the fingerprints it proves itself with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Address {
    name: String,
    host: String,
    port: u16,
    user: String,
    host_keys: Vec<String>,
}

/// All that this phone keeps of its host. None of it is a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Paired {
    phone: String,
    #[serde(flatten)]
    at: Address,
}

struct Phone {
    dir: PathBuf,
    keys: Arc<dyn Keys>,
    host: Mutex<Option<Paired>>,
    everyday: link::Everyday,
    pending: Mutex<Option<pairing::Pending>>,
    canceled: Notify,
    alerted: AtomicBool,
}

static PHONE: OnceLock<Phone> = OnceLock::new();
const FILE: &str = "host.json";

fn phone() -> Result<&'static Phone, Failure> {
    PHONE.get().ok_or(Failure::Unavailable)
}

impl Phone {
    fn host(&self) -> MutexGuard<'_, Option<Paired>> {
        self.host.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pending(&self) -> MutexGuard<'_, Option<pairing::Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn keep(&self, host: Paired) -> Result<Host, Failure> {
        let record = serde_json::to_vec(&host).map_err(|_| Failure::Invalid)?;
        let part = self.dir.join("host.json.part");
        let _ = fs::remove_file(&part);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        file.write_all(&record)?;
        file.sync_all()?;
        fs::rename(part, self.dir.join(FILE))?;
        *self.host() = Some(host);
        self.alerted.store(false, Ordering::Relaxed);
        status().ok_or(Failure::Unavailable)
    }
}

/// Once, before any other call. `dir` keeps the paired host. A record of it that
/// cannot be read is none: the owner pairs again.
pub fn install(dir: PathBuf, keys: Arc<dyn Keys>) -> Result<(), Failure> {
    fs::create_dir_all(&dir)?;
    let host = match fs::read(dir.join(FILE)) {
        Ok(record) => serde_json::from_slice(&record).ok(),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let phone = Phone {
        dir,
        keys,
        host: Mutex::new(host),
        everyday: Default::default(),
        pending: Mutex::new(None),
        canceled: Notify::new(),
        alerted: AtomicBool::new(false),
    };
    PHONE.set(phone).map_err(|_| Failure::Rejected)
}

pub(crate) fn installed() -> bool {
    PHONE.get().is_some()
}

pub fn status() -> Option<Host> {
    let host = PHONE.get()?.host().clone()?;
    Some(Host {
        name: host.at.name,
        phone: host.phone,
    })
}

/// The host still knows this phone: `fleet phone revoke` ends it there.
pub fn forget() -> Result<(), Failure> {
    let here = phone()?;
    match fs::remove_file(here.dir.join(FILE)) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
        _ => *here.host() = None,
    }
    crate::close_idle_sessions();
    Ok(())
}

/// Both sources are read through the paired host, which has a command for each.
pub(crate) fn source(target: Target) -> Result<(Paired, &'static str), Failure> {
    let host = phone()?.host().clone().ok_or(Failure::Offline)?;
    let command = match target {
        Target::Local => "local",
        Target::MacbookWork => "macbook-work",
    };
    Ok((host, command))
}

impl Session {
    /// One channel of the connection that the everyday exchanges share.
    pub(crate) async fn everyday(host: Paired, source: &'static str) -> Result<Self, Failure> {
        let here = phone()?;
        let (stream, link) = here.everyday.run(&host, &*here.keys, source).await?;
        let mut session = Self::over(host, source, stream);
        session.link = Some(Shared(link));
        Ok(session)
    }

    /// A connection for one decision, open once the owner has put their finger.
    /// They take their time, so the budget of the exchange starts after it.
    pub(crate) async fn deciding(target: Target, reason: String) -> Result<Self, Failure> {
        let (host, source) = source(target)?;
        let link = link::login(&host.at, &*phone()?.keys, Key::Decision, reason).await?;
        let stream = link::run(Arc::new(link), source).await?;
        Ok(Self::over(host, source, stream))
    }

    fn over(host: Paired, source: &'static str, stream: DuplexStream) -> Self {
        let (reader, writer) = split(stream);
        Self {
            endpoint: Endpoint::Phone(host, source),
            reader: BufReader::new(Box::new(reader)),
            writer: Box::new(writer),
            _ssh: None,
            negotiated: None,
            used: Instant::now(),
            link: None,
        }
    }
}

/// The connection that a session of the everyday exchanges is on.
#[derive(Clone)]
pub(crate) struct Shared(Arc<link::Link>);

impl Shared {
    /// Another session, of any source, found it dead.
    pub(crate) fn dead(&self) -> bool {
        self.0.dead.load(Ordering::Relaxed)
    }

    /// Ends once it is dead, after which the next session opens another one.
    pub(crate) async fn lost(self) {
        link::silent(&self.0).await;
        if let Ok(here) = phone() {
            here.everyday.forget(&self.0).await;
        }
    }
}

/// One question that the bridge of `host` answers itself.
async fn ask(
    (host, source): (Paired, &'static str),
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    let mut session = Session::everyday(host, source).await?;
    let (reader, writer) = (&mut session.reader, &mut session.writer);
    crate::request(reader, writer, method, Some(params), 0).await
}

/// The calls of the attachments wait for the disk on a desktop, and for the host here,
/// on a runtime with several threads, as the one of Tauri is.
pub(crate) fn attachment<T: DeserializeOwned>(
    method: &str,
    params: Value,
    budget: Duration,
) -> Result<T, Failure> {
    let runtime = Handle::try_current()
        .ok()
        .filter(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread)
        .ok_or(Failure::Unavailable)?;
    let asked = timeout(budget, ask(source(Target::Local)?, method, params));
    let result = block_in_place(|| runtime.block_on(asked)).map_err(|_| Failure::Timeout)??;
    serde_json::from_value(result).map_err(|_| Failure::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_attachment_fails_where_nothing_can_wait_for_it() {
        let ask = || attachment::<Value>("phone-attachment-read", Value::Null, Duration::ZERO);
        assert_eq!(ask(), Err(Failure::Unavailable));
        assert_eq!(
            std::thread::spawn(ask).join().unwrap(),
            Err(Failure::Unavailable)
        );
    }
}
