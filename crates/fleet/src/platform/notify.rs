//! Native macOS sender; legacy transports remain available until Fleet is authorized.

use crate::exec::{ExecError, ExecOptions, exec_file};
use crate::runtime::{RuntimeError, Sound};
use std::path::{Path, PathBuf};

pub(crate) async fn show(
    binary: &Path,
    title: &str,
    subtitle: &str,
    body: &str,
    sound: Sound,
    link: Option<&str>,
    health: Option<crate::health::Recorder>,
) -> Result<bool, RuntimeError> {
    let sound = match sound {
        Sound::Request => "request",
        Sound::Done => "done",
    };
    // The optional fifth field is the https URL a click on the banner opens.
    let args: Vec<String> = [title, subtitle, body, sound]
        .into_iter()
        .chain(link)
        .map(str::to_string)
        .collect();
    let options = ExecOptions {
        timeout_ms: 10_000,
        max_buffer: 16 * 1024,
        ..ExecOptions::default()
    };
    let (health, options) = (&health, &options);
    let run = |args: Vec<String>| async move {
        let span = health
            .as_ref()
            .map(|health| health.command(&binary.to_string_lossy()));
        let result = exec_file(&binary.to_string_lossy(), &args, options).await;
        if let Some(span) = span {
            span.finish(match &result {
                Ok(_) | Err(ExecError::Exited { code: Some(3), .. }) => crate::health::Outcome::Ok,
                Err(ExecError::Killed) => crate::health::Outcome::Timeout,
                Err(_) => crate::health::Outcome::Failed,
            });
        }
        result
    };
    let mut result = run(args.clone()).await;
    // Exit 2 is emitted before anything is posted, so a refused link is retried without it.
    if link.is_some() && matches!(result, Err(ExecError::Exited { code: Some(2), .. })) {
        result = run(args[..4].to_vec()).await;
    }
    match result {
        Ok(_) => Ok(true),
        // Both codes are emitted only when no native notification was accepted.
        Err(ExecError::Exited {
            code: Some(3 | 5), ..
        }) => Ok(false),
        Err(error) => {
            let (code, message) = match error {
                ExecError::Killed => (
                    "timeout",
                    "Fleet notification service did not answer within 10000 ms".to_string(),
                ),
                ExecError::MaxBuffer => (
                    "notification_failed",
                    "Fleet notification output is too large".to_string(),
                ),
                ExecError::Spawn { message } => {
                    (crate::runtime::code::NOTIFICATION_NOT_STARTED, message)
                }
                ExecError::Exited {
                    stderr, message, ..
                } => (
                    "notification_failed",
                    if stderr.trim().is_empty() {
                        message
                    } else {
                        stderr.trim().to_string()
                    },
                ),
            };
            Err(RuntimeError {
                code: code.to_string(),
                message,
            })
        }
    }
}

/// Install the signed helper from this build. No Launch Services registration or
/// permission request occurs here; tests can inspect the extracted bundle safely.
#[cfg(target_os = "macos")]
pub fn install(data_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

    const FILES: &[(&str, &[u8], u32)] = &[
        (
            "Info.plist",
            include_bytes!(concat!(env!("OUT_DIR"), "/Fleet.app/Contents/Info.plist")),
            0o644,
        ),
        (
            "MacOS/fleet-notify",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/Fleet.app/Contents/MacOS/fleet-notify"
            )),
            0o755,
        ),
        (
            "Resources/fleet.icns",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/Fleet.app/Contents/Resources/fleet.icns"
            )),
            0o644,
        ),
        (
            "Resources/Glass.aiff",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/Fleet.app/Contents/Resources/Glass.aiff"
            )),
            0o644,
        ),
        (
            "Resources/Hero.aiff",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/Fleet.app/Contents/Resources/Hero.aiff"
            )),
            0o644,
        ),
        (
            "_CodeSignature/CodeResources",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/Fleet.app/Contents/_CodeSignature/CodeResources"
            )),
            0o644,
        ),
    ];
    let target = data_dir.join("Fleet.app");
    let binary = target.join("Contents/MacOS/fleet-notify");
    if FILES.iter().all(|(name, bytes, _)| {
        fs::read(target.join("Contents").join(name)).is_ok_and(|existing| existing == *bytes)
    }) {
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
        return Ok(Some(binary));
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir)?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(std::io::Error::other)?
        .as_nanos();
    let staging = data_dir.join(format!(".Fleet.{}.{nonce}.app", std::process::id()));
    let backup = data_dir.join(format!(".Fleet.{}.{nonce}.old", std::process::id()));
    fs::create_dir(&staging)?;
    let result = (|| {
        for (name, bytes, mode) in FILES {
            let path = staging.join("Contents").join(name);
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(path.parent().expect("bundle parent"))?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(*mode)
                .open(&path)?;
            file.write_all(bytes)?;
            file.set_permissions(fs::Permissions::from_mode(*mode))?;
        }
        // Publish the complete signed bundle. A failed swap restores the old one;
        // an interrupted staging write never changes the current sender.
        let previous = match fs::rename(&target, &backup) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        if let Err(error) = fs::rename(&staging, &target) {
            if previous {
                let _ = fs::rename(&backup, &target);
            }
            return Err(error);
        }
        if previous {
            let _ = fs::remove_dir_all(&backup);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result?;
    Ok(Some(binary))
}

#[cfg(not(target_os = "macos"))]
pub fn install(_data_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    Ok(None)
}
