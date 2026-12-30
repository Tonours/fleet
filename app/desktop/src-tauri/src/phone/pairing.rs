//! The code on the screen of the host opens one session, which can only give it
//! the keys of this phone. The owner compares a number, then confirms there.
use super::{Address, Host, Key, PHONE, Paired, Phone, link, phone};
use crate::attachments::decode_base64;
use crate::{DEADLINE, Failure};
use russh::keys::ssh_key::sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::time::timeout;

/// The life of a code, so the longest that the owner can take to confirm.
const CONFIRM: Duration = Duration::from_secs(120);

/// The number to compare with the one that the host shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pairing {
    pub host: String,
    pub check: String,
}

/// A pairing that waits for the owner, on the session that enrolled.
pub(super) struct Pending {
    at: Address,
    host: BufReader<DuplexStream>,
}

#[derive(Deserialize)]
struct Code {
    v: u8,
    pairing: String,
    seed: String,
    #[serde(flatten)]
    at: Address,
}

fn read(code: &str) -> Option<(Code, [u8; 32])> {
    let text = code.trim().strip_prefix("fleet-phone:1:")?;
    if text.contains(['+', '/', '=']) {
        return None;
    }
    let json = decode_base64(&text.replace('-', "+").replace('_', "/"))?;
    let code: Code = serde_json::from_slice(&json).ok()?;
    let seed = decode_base64(&code.seed)?.try_into().ok()?;
    (code.v == 1 && !code.at.host_keys.is_empty()).then_some((code, seed))
}

/// Both ends compute it: the one that the host sends proves nothing.
fn check(pairing: &str, host_key: &str, everyday: &str, decision: &str) -> String {
    let text = format!("fleet-phone-check:1\n{pairing}\n{host_key}\n{everyday}\n{decision}\n");
    let digest = Sha256::digest(text);
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    format!("{:06}", number % 1_000_000)
}

/// The next line of the host: how far the pairing is, or why it ended.
async fn told(host: &mut BufReader<DuplexStream>, state: &str) -> Result<Value, Failure> {
    let mut line = Vec::new();
    host.take(64 * 1024).read_until(b'\n', &mut line).await?;
    if line.is_empty() {
        return Err(Failure::Offline);
    }
    let reply: Value = serde_json::from_slice(&line).map_err(|_| Failure::Invalid)?;
    match reply["code"].as_str() {
        _ if reply["ok"] == true && reply["state"] == state => Ok(reply),
        Some("refused" | "used") => Err(Failure::Refused),
        Some("expired") => Err(Failure::Timeout),
        Some("invalid") => Err(Failure::Rejected),
        _ => Err(Failure::Invalid),
    }
}

async fn enroll(here: &Phone, code: &str, name: String) -> Result<(Pairing, Pending), Failure> {
    let (code, seed) = read(code).ok_or(Failure::Rejected)?;
    let text = async |key| {
        let public = link::public(&*here.keys, key).await?;
        public.to_openssh().map_err(|_| Failure::Invalid)
    };
    let (everyday, decision) = (text(Key::Everyday).await?, text(Key::Decision).await?);
    let check = check(&code.pairing, &code.at.host_keys[0], &everyday, &decision);
    let link = link::enrolling(&code.at, &seed).await?;
    let mut host = BufReader::new(link::run(Arc::new(link), "enroll").await?);
    let keys = json!({"v": 1, "name": name, "everyday": everyday, "decision": decision});
    host.write_all(format!("{keys}\n").as_bytes()).await?;
    if told(&mut host, "waiting").await?["check"] != check {
        return Err(Failure::Refused);
    }
    let name = code.at.name.clone();
    Ok((Pairing { host: name, check }, Pending { at: code.at, host }))
}

/// Gives the host the keys of this phone, which it calls `phone`. A code that is
/// none is `Rejected`, one that expired is `Timeout`, and one that was used, or
/// whose host is another, is `Refused`.
pub async fn pair_start(code: String, phone: String) -> Result<Pairing, Failure> {
    pair_cancel();
    let here = self::phone()?;
    let canceled = here.canceled.notified();
    tokio::select! {
        biased;
        () = canceled => Err(Failure::Canceled),
        enrolled = timeout(DEADLINE, enroll(here, &code, phone)) => {
            let (pairing, pending) = enrolled.map_err(|_| Failure::Timeout)??;
            *here.pending() = Some(pending);
            Ok(pairing)
        }
    }
}

/// Waits for the owner, who has two minutes, and keeps the host they confirmed.
pub async fn pair_wait() -> Result<Host, Failure> {
    let here = phone()?;
    let canceled = here.canceled.notified();
    let mut pending = here.pending().take().ok_or(Failure::Canceled)?;
    let reply = tokio::select! {
        biased;
        () = canceled => return Err(Failure::Canceled),
        reply = timeout(CONFIRM, told(&mut pending.host, "paired")) => {
            reply.map_err(|_| Failure::Timeout)??
        }
    };
    let phone = reply["phone"].as_str().ok_or(Failure::Invalid)?.to_owned();
    here.keep(Paired {
        phone,
        at: pending.at,
    })
}

/// The host ends a pairing that is cut.
pub fn pair_cancel() {
    if let Some(here) = PHONE.get() {
        here.pending().take();
        here.canceled.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::encode_base64;

    #[test]
    fn a_code_is_read_whole_or_not_at_all() {
        let shown = |code: &Value| {
            let text = encode_base64(code.to_string().as_bytes());
            let text = text.replace('+', "-").replace('/', "_").replace('=', "");
            format!("fleet-phone:1:{text}")
        };
        let at = json!({"name":"~~~~~?????","host":"tower","port":22,"user":"me",
            "hostKeys":["SHA256:AAAA"]});
        let mut code = at.clone();
        code["v"] = json!(1);
        code["pairing"] = json!("p-1");
        code["seed"] = json!(encode_base64(&[7; 32]));
        let text = shown(&code);
        assert!(text.contains('-') && text.contains('_'));
        let (held, seed) = read(&format!(" {text}\n")).unwrap();
        assert_eq!((&*held.pairing, seed), ("p-1", [7; 32]));
        assert_eq!(serde_json::to_value(held.at).unwrap(), at);

        for (key, value) in [
            ("v", json!(2)),
            ("port", json!(65536)),
            ("user", json!(null)),
            ("hostKeys", json!([])),
            ("seed", json!(encode_base64(&[7; 31]))),
        ] {
            let mut other = code.clone();
            other[key] = value;
            assert!(read(&shown(&other)).is_none(), "{key}");
        }
        let (padded, next) = (format!("{text}="), text.replace(":1:", ":2:"));
        for other in ["", "https://example.com", &padded, &next, &text[..99]] {
            assert!(read(other).is_none(), "{other}");
        }
    }

    #[test]
    fn the_check_keeps_its_leading_zeros() {
        let key = |text: &str| format!("ecdsa-sha2-nistp256 {text}");
        let shown = |pairing| check(pairing, "SHA256:AAAA", &key("EEEE"), &key("DDDD"));
        assert_eq!([shown("p-38"), shown("p-5")], ["002805", "052289"]);
    }
}
