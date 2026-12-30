//! The host sends its alerts through Google, which carries how many requests
//! wait and nothing of them. This phone tells the host where they go.
use super::{BoxFuture, Paired, ask, phone, source};
use crate::{DEADLINE, Failure, Target};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use tokio::time::timeout;

/// What names the Firebase project of the owner. The host alone keeps it.
#[derive(Serialize, Deserialize)]
pub struct Firebase {
    project: String,
    sender: String,
    app: String,
    key: String,
}

/// What Android does for the alerts.
pub trait Alerts: Send + Sync {
    /// The id that Google delivers to. None without Google Play services, or when
    /// the owner, who is asked once, refused the notifications.
    fn register(&self, firebase: Firebase) -> BoxFuture<'_, Result<Option<String>, Failure>>;
    fn unregister(&self) -> BoxFuture<'_, Result<(), Failure>>;
}

#[derive(Deserialize)]
struct Reply {
    firebase: Option<Firebase>,
}

async fn push(host: &(Paired, &'static str), params: Value) -> Result<Option<Firebase>, Failure> {
    let reply = timeout(DEADLINE, ask(host.clone(), "phone-push", params)).await;
    let reply = reply.map_err(|_| Failure::Timeout)??;
    let Reply { firebase } = serde_json::from_value(reply).map_err(|_| Failure::Invalid)?;
    Ok(firebase)
}

/// Asks the host for alerts, once in the life of the process and once more after
/// a pairing. The owner can take their time to answer Android, so nothing waits
/// for it. Paired with another host meanwhile, the phone does not send it an id of
/// this one's project. An older host refuses the method: it has no alerts to send.
pub async fn alerts(android: &dyn Alerts) -> Result<(), Failure> {
    if phone()?.alerted.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    let host = source(Target::Local)?;
    let firebase = match push(&host, json!({})).await {
        Err(Failure::Refused) => None,
        reply => reply?,
    };
    let Some(firebase) = firebase else {
        return android.unregister().await;
    };
    let fid = android.register(firebase).await?;
    push(&host, json!({ "fid": fid })).await?;
    Ok(())
}
