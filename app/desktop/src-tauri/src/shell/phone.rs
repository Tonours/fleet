//! What the window asks of the phone: its keys, its alerts, its camera and its browser.
use crate::Failure;
use crate::phone::{self, Alerts, BoxFuture, Firebase, Key, Keys, Pairing, SignFailure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, State, Webview, Wry};

/// Where the Kotlin side of the plugins is.
const PACKAGE: &str = "com.tonours.fleet.desktop";

/// The word that the Kotlin side refuses with. A failure of Tauri has none.
fn refusal(error: PluginInvokeError) -> Option<String> {
    match error {
        PluginInvokeError::InvokeRejected(refused) => refused.message,
        _ => None,
    }
}

#[derive(Clone)]
pub struct Keystore(PluginHandle<Wry>);

impl Keystore {
    async fn ask<T: DeserializeOwned>(&self, what: &str, args: Value) -> Result<T, SignFailure> {
        let answer = self.0.run_mobile_plugin_async(what, args).await;
        answer.map_err(|error| match refusal(error).as_deref() {
            Some("locked") => SignFailure::Locked,
            Some("canceled") => SignFailure::Canceled,
            Some("invalidated") => SignFailure::Invalidated,
            _ => SignFailure::Unavailable,
        })
    }
}

fn alias(key: Key) -> &'static str {
    match key {
        Key::Everyday => "everyday",
        Key::Decision => "decision",
    }
}

impl Keys for Keystore {
    /// Each pairing makes new keys: a host refuses one that it already has.
    fn public(&self, key: Key) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>> {
        let make = phone::status().is_none();
        Box::pin(self.ask("publicKey", json!({"key": alias(key), "make": make})))
    }

    fn sign(
        &self,
        key: Key,
        data: Vec<u8>,
        reason: String,
    ) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>> {
        Box::pin(self.ask(
            "sign",
            json!({"key": alias(key), "data": data, "reason": reason}),
        ))
    }
}

pub struct Messaging(PluginHandle<Wry>);

impl Messaging {
    /// Kotlin says in the log what failed.
    async fn ask<T: DeserializeOwned>(
        &self,
        what: &str,
        args: impl Serialize,
    ) -> Result<T, Failure> {
        let answer = self.0.run_mobile_plugin_async(what, args).await;
        answer.map_err(|_| Failure::Unavailable)
    }
}

impl Alerts for Messaging {
    fn register(&self, firebase: Firebase) -> BoxFuture<'_, Result<Option<String>, Failure>> {
        Box::pin(self.ask("register", firebase))
    }

    fn unregister(&self) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(self.ask("unregister", ()))
    }
}

/// After each reply of the host, which waits for none of it.
pub fn alert(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(failure) = phone::alerts(app.state::<Messaging>().inner()).await {
            eprintln!("no alerts for this phone: {failure:?}");
        }
    });
}

pub struct Shell(PluginHandle<Wry>);

impl Shell {
    pub async fn open(&self, url: &str) -> Result<(), PluginInvokeError> {
        let args = json!({"url": url});
        self.0.run_mobile_plugin_async("open", args).await
    }
}

pub fn keys() -> TauriPlugin<Wry> {
    Builder::new("fleet-keys")
        .setup(|app, api| {
            let keystore = Keystore(api.register_android_plugin(PACKAGE, "KeysPlugin")?);
            phone::install(app.path().app_data_dir()?, Arc::new(keystore.clone()))
                .map_err(|failure| format!("{failure:?}"))?;
            app.manage(keystore);
            Ok(())
        })
        .build()
}

pub fn alerts() -> TauriPlugin<Wry> {
    Builder::new("fleet-alerts")
        .setup(|app, api| {
            app.manage(Messaging(
                api.register_android_plugin(PACKAGE, "AlertsPlugin")?,
            ));
            Ok(())
        })
        .build()
}

pub fn shell() -> TauriPlugin<Wry> {
    Builder::new("fleet-shell")
        .setup(|app, api| {
            app.manage(Shell(api.register_android_plugin(PACKAGE, "ShellPlugin")?));
            Ok(())
        })
        .build()
}

#[tauri::command]
pub fn phone_status() -> Value {
    match phone::status() {
        Some(host) => json!({"paired": true, "name": host.name}),
        None => json!({"paired": false}),
    }
}

#[tauri::command]
pub async fn phone_scan(
    webview: Webview,
    shell: State<'_, Shell>,
) -> Result<Option<String>, Failure> {
    let scan = shell
        .0
        .run_mobile_plugin_with_webview_async(&webview, "scan", ());
    scan.await.map_err(|error| match refusal(error).as_deref() {
        Some("refused") => Failure::Refused,
        _ => Failure::Unavailable,
    })
}

/// A paired phone forgets its host first: its keys open that one alone.
#[tauri::command]
pub async fn phone_pair_start(code: String, shell: State<'_, Shell>) -> Result<Pairing, Failure> {
    if phone::status().is_some() {
        return Err(Failure::Invalid);
    }
    let model = shell.0.run_mobile_plugin_async("model", ()).await;
    phone::pair_start(code, model.map_err(|_| Failure::Unavailable)?).await
}

#[tauri::command]
pub async fn phone_pair_wait() -> Result<Value, Failure> {
    let host = phone::pair_wait().await?;
    Ok(json!({"name": host.name}))
}

#[tauri::command]
pub fn phone_pair_cancel() {
    phone::pair_cancel();
}

/// The host goes first, then what the phone keeps for it. Once it is gone, a failure means that its keys are still there:
/// the window says how to end them. One of the alerts leaves nothing to do, as a phone without a host shows none.
#[tauri::command]
pub async fn phone_forget(
    keystore: State<'_, Keystore>,
    messaging: State<'_, Messaging>,
) -> Result<(), Failure> {
    phone::forget()?;
    if let Err(failure) = messaging.ask::<()>("forget", ()).await {
        eprintln!("the alerts of the last host are still there: {failure:?}");
    }
    Ok(keystore.ask::<()>("forget", Value::Null).await?)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Vibration {
    LongPress,
    Confirm,
}

#[tauri::command]
pub async fn phone_vibrate(kind: Vibration, shell: State<'_, Shell>) -> Result<(), Failure> {
    let args = json!({"kind": kind});
    shell
        .0
        .run_mobile_plugin_async::<()>("vibrate", args)
        .await
        .map_err(|_| Failure::Unavailable)
}
