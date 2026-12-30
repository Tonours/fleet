//! A phone reads both sources through the host it is paired with, over a
//! confined SSH key. The terms are in `docs/spec/phone-link.md`.
use crate::Failure;
use serde::Serialize;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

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

/// The number to compare with the one that the host shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pairing {
    pub host: String,
    pub check: String,
}

/// Once, before any other call. `dir` keeps the paired host.
pub fn install(_dir: PathBuf, _keys: Arc<dyn Keys>) -> Result<(), Failure> {
    Err(Failure::Unavailable)
}

pub fn status() -> Option<Host> {
    None
}

pub async fn pair_start(_code: String, _phone: String) -> Result<Pairing, Failure> {
    Err(Failure::Unavailable)
}

pub async fn pair_wait() -> Result<Host, Failure> {
    Err(Failure::Unavailable)
}

pub fn pair_cancel() {}

pub fn forget() -> Result<(), Failure> {
    Err(Failure::Unavailable)
}
