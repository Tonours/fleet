//! What the window asks of the phone: its keys, its camera and its browser.
use crate::Failure;
use crate::phone::{self, BoxFuture, Key, Keys, Pairing, SignFailure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, State, Webview, Wry};

/// Where the Kotlin side of both plugins is.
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

    async fn forget(&self) -> Result<(), SignFailure> {
        self.ask("forget", Value::Null).await
    }
}

fn alias(key: Key) -> &'static str {
    match key {
        Key::Everyday => "everyday",
        Key::Decision => "decision",
    }
}

impl Keys for Keystore {
    /// Only a pairing makes keys: the host knows no other one.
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

/// A host refuses a key that it already has, so each pairing brings new ones.
#[tauri::command]
pub async fn phone_pair_start(
    code: String,
    keystore: State<'_, Keystore>,
    shell: State<'_, Shell>,
) -> Result<Pairing, Failure> {
    if phone::status().is_none() {
        keystore.forget().await?;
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

#[tauri::command]
pub async fn phone_forget(keystore: State<'_, Keystore>) -> Result<(), Failure> {
    phone::forget()?;
    Ok(keystore.forget().await?)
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
