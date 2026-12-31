//! The SSH connections of a phone, which has no `ssh` program. The host proves
//! itself before anything is signed, and runs its own command whatever is asked.
use super::{Address, Key, Keys, Paired, SignFailure};
use crate::Failure;
use russh::ChannelId;
use russh::client::{self, AuthResult, Handle};
use russh::keys::agent::AgentIdentity;
use russh::keys::ssh_encoding::Encode;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::public::{EcdsaPublicKey, KeyData};
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use std::future::pending;
use std::net::Shutdown;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::io::{DuplexStream, copy, duplex, split};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::{sleep, timeout};

/// To reach the host or to open a channel, as the `ConnectTimeout` of the desktop.
const SETUP: Duration = Duration::from_secs(5);
/// How long an answer may take before its connection has to show that it lives,
/// then how long until it has to again.
const DOUBT: Duration = Duration::from_secs(1);
/// For the owner to put their finger: sshd ends a longer login itself.
const LOGIN: Duration = Duration::from_secs(120);

/// The fingerprints that the host may prove, and how much it has said since.
pub(super) struct Pinned {
    keys: Vec<String>,
    heard: Arc<AtomicUsize>,
}

/// A connection, and what has come by it so far.
pub(super) struct Link {
    ssh: Handle<Pinned>,
    heard: Arc<AtomicUsize>,
    /// Nothing answered on it any more.
    silent: AtomicBool,
}

impl Link {
    /// Closed, or open and silent: nothing more comes by it.
    pub(super) fn dead(&self) -> bool {
        self.is_closed() || self.silent.load(Ordering::Relaxed)
    }
}

impl Deref for Link {
    type Target = Handle<Pinned>;

    fn deref(&self) -> &Self::Target {
        &self.ssh
    }
}

impl DerefMut for Link {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.ssh
    }
}

impl client::Handler for Pinned {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        shown: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(
            matches!(shown, PublicKeyOrCertificate::PublicKey { key, .. }
            if self.keys.contains(&key.fingerprint(HashAlg::Sha256).to_string())),
        )
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        self.heard.fetch_add(data.len(), Ordering::Relaxed);
        Ok(())
    }
}

impl From<SignFailure> for Failure {
    fn from(failure: SignFailure) -> Self {
        match failure {
            SignFailure::Locked => Self::Locked,
            SignFailure::Canceled => Self::Canceled,
            SignFailure::Invalidated => Self::Invalidated,
            SignFailure::Unavailable => Self::Unavailable,
        }
    }
}

impl From<russh::SendError> for Failure {
    fn from(_: russh::SendError) -> Self {
        Self::Offline
    }
}

/// Signs a login with a key that never leaves its keystore.
struct Pen<'a> {
    keys: &'a dyn Keys,
    key: Key,
    reason: String,
}

impl russh::Signer for Pen<'_> {
    type Error = Failure;

    async fn auth_sign(
        &mut self,
        _: &AgentIdentity,
        _: Option<HashAlg>,
        mut data: Vec<u8>,
    ) -> Result<Vec<u8>, Failure> {
        let der = self
            .keys
            .sign(self.key, data.clone(), self.reason.clone())
            .await?;
        signature(&der)
            .ok_or(Failure::Invalid)?
            .encode(&mut data)
            .map_err(|_| Failure::Invalid)?;
        Ok(data)
    }
}

/// An ASN.1 signature in the form of SSH. Both write the two integers the same way.
fn signature(der: &[u8]) -> Option<Vec<u8>> {
    let [0x30, length, 0x02, r, rest @ ..] = der else {
        return None;
    };
    let (r, rest) = rest.split_at_checked(usize::from(*r))?;
    let [0x02, size, s @ ..] = rest else {
        return None;
    };
    if der.len() != usize::from(*length) + 2 || s.len() != usize::from(*size) {
        return None;
    }
    let mut integers = Vec::new();
    r.encode(&mut integers).ok()?;
    s.encode(&mut integers).ok()?;
    let mut signature = Vec::new();
    "ecdsa-sha2-nistp256".encode(&mut signature).ok()?;
    integers.encode(&mut signature).ok()?;
    Some(signature)
}

pub(super) async fn public(keys: &dyn Keys, key: Key) -> Result<PublicKey, Failure> {
    match EcdsaPublicKey::from_sec1_bytes(&keys.public(key).await?) {
        Ok(point @ EcdsaPublicKey::NistP256(_)) => Ok(PublicKey::new(KeyData::Ecdsa(point), "")),
        _ => Err(Failure::Invalid),
    }
}

/// `russh` goes on alone with a handshake that nobody waits for any more, so its
/// socket is closed under it.
struct Handshake(Option<std::net::TcpStream>);

impl Drop for Handshake {
    fn drop(&mut self) {
        if let Some(socket) = &self.0 {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

/// Connects, then asks as often as the desktop whether the host is still there.
async fn reach(at: &Address) -> Result<Link, Failure> {
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(5)),
        keepalive_max: 2,
        ..Default::default()
    };
    let ssh = async {
        let socket = TcpStream::connect((at.host.as_str(), at.port)).await?;
        socket.set_nodelay(true)?;
        let socket = socket.into_std()?;
        let mut handshake = Handshake(Some(socket.try_clone()?));
        let socket = TcpStream::from_std(socket)?;
        let heard = Arc::new(AtomicUsize::new(0));
        let pinned = Pinned {
            keys: at.host_keys.clone(),
            heard: heard.clone(),
        };
        let ssh = client::connect_stream(Arc::new(config), socket, pinned).await?;
        handshake.0 = None;
        Ok(Link {
            ssh,
            heard,
            silent: AtomicBool::new(false),
        })
    };
    match timeout(SETUP, ssh).await {
        Ok(Ok(ssh)) => Ok(ssh),
        Ok(Err(russh::Error::UnknownKey)) => Err(Failure::Refused),
        _ => Err(Failure::Offline),
    }
}

/// A refusal is final for the window, so a host that went away is none.
fn accepted(ssh: Link, login: AuthResult) -> Result<Link, Failure> {
    match login {
        AuthResult::Success => Ok(ssh),
        _ if ssh.is_closed() => Err(Failure::Offline),
        _ => Err(Failure::Refused),
    }
}

pub(super) async fn login(
    at: &Address,
    keys: &dyn Keys,
    key: Key,
    reason: String,
) -> Result<Link, Failure> {
    let public = public(keys, key).await?;
    let mut ssh = reach(at).await?;
    let mut pen = Pen { keys, key, reason };
    let login = ssh.authenticate_publickey_with(&at.user, public, None, &mut pen);
    let login = timeout(LOGIN, login)
        .await
        .map_err(|_| Failure::Canceled)??;
    accepted(ssh, login)
}

/// Opens the session that can only enroll.
pub(super) async fn enrolling(at: &Address, seed: &[u8; 32]) -> Result<Link, Failure> {
    let key = PrivateKey::from(Ed25519Keypair::from_seed(seed));
    let key = PrivateKeyWithHashAlg::new(Arc::new(key), None);
    let mut ssh = reach(at).await?;
    let login = ssh
        .authenticate_publickey(&at.user, key)
        .await
        .map_err(|_| Failure::Offline)?;
    accepted(ssh, login)
}

/// Runs `command` on a channel of its own, which lasts as long as the stream and
/// keeps its connection open. A task closes it: any thread can drop the stream.
pub(super) async fn run(link: Arc<Link>, command: &str) -> Result<DuplexStream, Failure> {
    let Ok(Ok(channel)) = timeout(SETUP, link.channel_open_session()).await else {
        return Err(Failure::Offline);
    };
    channel
        .exec(false, command)
        .await
        .map_err(|_| Failure::Offline)?;
    let (near, far) = duplex(64 * 1024);
    tokio::spawn(async move {
        let _link = link;
        let (mut answers, mut asks) = split(channel.into_stream());
        let (mut asked, mut answered) = split(far);
        tokio::select! {
            _ = copy(&mut asked, &mut asks) => {}
            _ = copy(&mut answers, &mut answered) => {}
        }
    });
    Ok(near)
}

/// Ends when nothing comes by `link`, as late as for an exchange that opens a
/// channel. A slow link has its answers wait behind the data, which proves it too.
pub(super) async fn silent(link: &Link) {
    loop {
        sleep(DOUBT).await;
        if link.silent.load(Ordering::Relaxed) {
            return;
        }
        let heard = link.heard.load(Ordering::Relaxed);
        match timeout(SETUP - DOUBT, link.send_ping()).await {
            // Closed: its channels end too, after an answer that has already arrived.
            Ok(Err(_)) => pending().await,
            Err(_) if link.heard.load(Ordering::Relaxed) == heard => {
                link.silent.store(true, Ordering::Relaxed);
                return;
            }
            _ => {}
        }
    }
}

/// The connection that the everyday exchanges share, open while one of them is.
#[derive(Default)]
pub(super) struct Everyday(Mutex<Shared>);

#[derive(Default)]
struct Shared {
    host: Option<Paired>,
    link: Weak<Link>,
    failed: Option<(Instant, Failure)>,
}

impl Everyday {
    /// Runs `command` on the shared connection. A phone that slept or changed
    /// network keeps one that answers nothing: another takes its place, once.
    pub(super) async fn run(
        &self,
        host: &Paired,
        keys: &dyn Keys,
        command: &str,
    ) -> Result<(DuplexStream, Arc<Link>), Failure> {
        let link = self.link(host, keys, None).await?;
        if let Ok(stream) = run(link.clone(), command).await {
            return Ok((stream, link));
        }
        let link = self.link(host, keys, Some(&link)).await?;
        Ok((run(link.clone(), command).await?, link))
    }

    /// The shared connection, or a new one in the place of a dead one. Whoever
    /// waited for an attempt that failed shares its failure: their own would take
    /// as long.
    async fn link(
        &self,
        host: &Paired,
        keys: &dyn Keys,
        dead: Option<&Arc<Link>>,
    ) -> Result<Arc<Link>, Failure> {
        let asked = Instant::now();
        let mut shared = self.0.lock().await;
        if let Some(link) = shared.link.upgrade()
            && shared.host.as_ref() == Some(host)
            && !link.dead()
            && !dead.is_some_and(|dead| Arc::ptr_eq(dead, &link))
        {
            return Ok(link);
        }
        if let Some((at, failure)) = shared.failed
            && at > asked
        {
            return Err(failure);
        }
        match login(&host.at, keys, Key::Everyday, String::new()).await {
            Ok(link) => {
                let link = Arc::new(link);
                shared.host = Some(host.clone());
                shared.link = Arc::downgrade(&link);
                Ok(link)
            }
            Err(failure) => {
                shared.failed = Some((Instant::now(), failure));
                Err(failure)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::{Disconnect, server};

    struct Host;

    impl server::Handler for Host {
        type Error = russh::Error;
    }

    #[tokio::test]
    async fn a_link_is_dead_once_its_host_closes_it() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let at = Address {
            name: String::new(),
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            user: String::new(),
            host_keys: vec![key.public_key().fingerprint(HashAlg::Sha256).to_string()],
        };
        let config = server::Config {
            keys: vec![key],
            ..Default::default()
        };
        let host = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let host = server::run_stream(Arc::new(config), socket, Host).await;
            host.unwrap().handle()
        });
        let Ok(link) = reach(&at).await else {
            panic!("no link");
        };
        assert!(!link.dead());
        let bye = Disconnect::ByApplication;
        let host = host.await.unwrap();
        host.disconnect(bye, String::new(), String::new())
            .await
            .unwrap();
        let closed = async {
            while !link.dead() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        assert!(timeout(DOUBT, closed).await.is_ok());
    }

    #[test]
    fn a_signature_keeps_its_two_integers() {
        let der = [0x30, 7, 2, 1, 5, 2, 2, 0, 0x80];
        let kind = b"\0\0\0\x13ecdsa-sha2-nistp256";
        let integers = [0, 0, 0, 11, 0, 0, 0, 1, 5, 0, 0, 0, 2, 0, 0x80];
        assert_eq!(signature(&der), Some([&kind[..], &integers].concat()));
        for length in 0..der.len() {
            assert_eq!(signature(&der[..length]), None);
        }
        assert_eq!(signature(&[&der[..], &[0]].concat()), None);
    }
}
