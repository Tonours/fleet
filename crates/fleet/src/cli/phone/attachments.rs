//! The attachments of a phone, on the disk of the host with those of the desktop, whose limits and names they keep
//! (`app/desktop/src-tauri/src/attachments.rs`).

use super::Places;
use super::class::SAVE;
use crate::phones::private_dir;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MIB: u64 = 1024 * 1024;
const MAX_FILES: usize = 8;
const MAX_FILE_BYTES: u64 = 15 * MIB;
const MAX_TOTAL_BYTES: u64 = 30 * MIB;
const MAX_PREVIEW_BYTES: u64 = 5 * MIB;
/// All that one phone keeps here.
const MAX_PHONE_BYTES: u64 = 500 * MIB;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    operation: String,
    files: Vec<Upload>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upload {
    name: String,
    mime: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
}

/// A code of the protocol and its text.
pub(super) type Refusal = (&'static str, String);

fn invalid<T>(why: impl Into<String>) -> Result<T, Refusal> {
    Err(("invalid", why.into()))
}

fn refused<T>(why: impl Into<String>) -> Result<T, Refusal> {
    Err(("refused", why.into()))
}

fn failed(error: io::Error) -> Refusal {
    ("error", format!("the attachments cannot be used: {error}"))
}

pub(super) fn answer(
    places: &Places,
    phone: &str,
    method: &str,
    params: Value,
) -> Result<Value, Refusal> {
    let root = places.data.join("exchange").join("attachments");
    let malformed = |error: serde_json::Error| ("invalid", error.to_string());
    if method == SAVE {
        save(
            &root,
            phone,
            serde_json::from_value(params).map_err(malformed)?,
            MAX_PHONE_BYTES,
        )
    } else {
        read(&root, serde_json::from_value(params).map_err(malformed)?)
    }
}

fn is_operation(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn file_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base
        .trim()
        .trim_start_matches('.')
        .chars()
        .map(|c| match c {
            ' ' | '.' | '-' | '_' => c,
            _ if c.is_ascii_alphanumeric() => c,
            _ => '_',
        })
        .collect();
    let name: String = clean.trim().replace(' ', "_").chars().take(100).collect();
    match name.as_str() {
        "" | "." | ".." => "fichier".into(),
        _ => name,
    }
}

fn mime_type(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .take(80)
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '.' | '+'))
        .collect();
    if clean.contains('/') {
        clean
    } else {
        "application/octet-stream".into()
    }
}

fn save(root: &Path, phone: &str, save: Save, quota: u64) -> Result<Value, Refusal> {
    if !is_operation(&save.operation) {
        return invalid("operation takes 1 to 100 letters, digits, dashes and underscores");
    }
    if !(1..=MAX_FILES).contains(&save.files.len()) {
        return invalid(format!("a message takes 1 to {MAX_FILES} files"));
    }
    let folder = root.join(format!("{phone}-{}", save.operation));
    let mut files = Vec::new();
    let mut saved = Vec::new();
    let mut total = 0;
    for (index, upload) in save.files.into_iter().enumerate() {
        let Ok(bytes) = STANDARD.decode(upload.data) else {
            return invalid("data must be base64");
        };
        let size = bytes.len() as u64;
        total += size;
        if size > MAX_FILE_BYTES || total > MAX_TOTAL_BYTES {
            return invalid("a file takes 15 MiB at most, and a message 30 MiB");
        }
        let name = file_name(&upload.name);
        let file = format!("{:02}-{name}", index + 1);
        saved.push(json!({
            "name": name,
            "mime": mime_type(&upload.mime),
            "size": size,
            "path": folder.join(&file).to_string_lossy(),
        }));
        files.push((file, bytes));
    }
    private_dir(root).map_err(failed)?;
    let held = File::open(root).map_err(failed)?;
    held.lock().map_err(failed)?;
    if folder.exists() {
        let same = files
            .iter()
            .all(|(name, bytes)| fs::read(folder.join(name)).is_ok_and(|kept| kept == *bytes))
            && fs::read_dir(&folder).map_err(failed)?.count() == files.len();
        if !same {
            return refused("this operation has already sent other files");
        }
        return Ok(Value::Array(saved));
    }
    if kept(root, phone).map_err(failed)? + total > quota {
        return refused("this phone has no room left for attachments");
    }
    let draft = root.join(format!(".{phone}"));
    let _ = fs::remove_dir_all(&draft);
    let write = || {
        private_dir(&draft)?;
        for (name, bytes) in &files {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(draft.join(name))?
                .write_all(bytes)?;
        }
        fs::rename(&draft, &folder)
    };
    write().map_err(|error| {
        let _ = fs::remove_dir_all(&draft);
        failed(error)
    })?;
    Ok(Value::Array(saved))
}

/// The bytes that `phone` already has here.
fn kept(root: &Path, phone: &str) -> io::Result<u64> {
    let mut total = 0;
    for folder in fs::read_dir(root)? {
        let folder = folder?;
        let name = folder.file_name();
        if !name.to_string_lossy().starts_with(&format!("{phone}-")) {
            continue;
        }
        for file in fs::read_dir(folder.path())? {
            total += file?.metadata()?.len();
        }
    }
    Ok(total)
}

fn read(root: &Path, read: Read) -> Result<Value, Refusal> {
    let outside = |_| ("refused", "this is not an attachment".to_string());
    let root = fs::canonicalize(root).map_err(outside)?;
    let path = fs::canonicalize(read.path).map_err(outside)?;
    if !path.starts_with(&root) {
        return refused("this is not an attachment");
    }
    let extension = path.extension().and_then(|text| text.to_str());
    let mime = match extension.unwrap_or_default().to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return refused("only images are shown"),
    };
    let meta = fs::metadata(&path).map_err(failed)?;
    if !meta.is_file() || meta.len() > MAX_PREVIEW_BYTES {
        return invalid("an image takes 5 MiB at most");
    }
    let bytes = fs::read(&path).map_err(failed)?;
    Ok(json!(format!(
        "data:{mime};base64,{}",
        STANDARD.encode(bytes)
    )))
}

#[cfg(test)]
mod tests {
    use super::super::class::READ;
    use super::super::tests::{ID, host};
    use super::*;
    use std::os::unix::fs::{MetadataExt, symlink};

    fn upload(name: &str, bytes: &[u8]) -> Value {
        json!({"name": name, "mime": "image/png", "data": STANDARD.encode(bytes)})
    }

    fn code(answer: Result<Value, Refusal>) -> &'static str {
        answer.expect_err("a refusal").0
    }

    #[test]
    fn a_phone_keeps_its_files_beside_those_of_the_desktop() {
        let (_dir, places) = host();
        let save = |operation: &str, files: Value| {
            answer(
                &places,
                ID,
                SAVE,
                json!({"operation": operation, "files": files}),
            )
        };
        let root = places.data.join("exchange/attachments");
        let folder = root.join(format!("{ID}-op_1"));
        let files = json!([upload("../../a photo.png", b"one"), upload("é.txt", b"")]);
        let saved = json!([
            {"name": "a_photo.png", "mime": "image/png", "size": 3, "path": folder.join("01-a_photo.png")},
            {"name": "_.txt", "mime": "image/png", "size": 0, "path": folder.join("02-_.txt")},
        ]);
        assert_eq!(save("op_1", files.clone()), Ok(saved.clone()));
        let file = folder.join("01-a_photo.png");
        assert_eq!(fs::read(&file).expect("file"), b"one");
        let mode = |path: &Path| fs::metadata(path).expect("metadata").mode() & 0o777;
        assert_eq!((mode(&folder), mode(&file)), (0o700, 0o600));

        assert_eq!(
            save("op_1", files.clone()),
            Ok(saved),
            "the same operation again"
        );
        assert_eq!(
            code(save("op_1", json!([upload("a photo.png", b"two")]))),
            "refused"
        );
        assert_eq!(code(save("op_1", json!([files[0]]))), "refused");
        assert_eq!(fs::read(&file).expect("file"), b"one");
        assert_eq!(
            fs::read_dir(&root).expect("folder").count(),
            1,
            "no draft stays"
        );
    }

    #[test]
    fn a_save_has_the_limits_of_the_desktop() {
        let (_dir, places) = host();
        let save = |params: Value| answer(&places, ID, SAVE, params);
        let one = json!([upload("a", b"a")]);
        for params in [
            json!({"operation": "", "files": one}),
            json!({"operation": "../a", "files": one}),
            json!({"operation": "a".repeat(101), "files": one}),
            json!({"operation": "a", "files": []}),
            json!({"operation": "a", "files": vec![upload("a", b"a"); 9]}),
            json!({"operation": "a", "files": [{"name": "a", "mime": "", "data": "no base64"}]}),
            json!({"operation": "a", "files": [upload("a", &vec![0; 15 * 1024 * 1024 + 1])]}),
            json!({"operation": "a", "files": one, "phone": "b"}),
            json!({"files": one}),
            Value::Null,
        ] {
            assert_eq!(code(save(params)), "invalid");
        }
        assert!(!places.data.join("exchange").exists());
        for (raw, name) in [
            ("a/b\\c d.png", "c_d.png"),
            (".hidden", "hidden"),
            ("..", "fichier"),
            ("", "fichier"),
            ("a\nb;$(c)", "a_b___c_"),
        ] {
            assert_eq!(file_name(raw), name, "{raw}");
        }
        assert_eq!(mime_type("image/png\r\nx: y"), "image/pngxy");
        assert_eq!(mime_type("png"), "application/octet-stream");
    }

    #[test]
    fn a_phone_has_its_share_of_the_disk() {
        let (_dir, places) = host();
        let root = places.data.join("exchange/attachments");
        let put = |phone: &str, operation: &str, bytes: &[u8]| {
            let files = json!({"operation": operation, "files": [upload("a", bytes)]});
            save(
                &root,
                phone,
                serde_json::from_value(files).expect("save"),
                10,
            )
        };
        assert!(put(ID, "a", b"123456").is_ok());
        assert_eq!(code(put(ID, "b", b"12345")), "refused");
        assert!(
            put(ID, "a", b"123456").is_ok(),
            "a file that is there costs nothing more"
        );
        assert!(put("ba9876543210", "a", b"1234567890").is_ok());
        assert!(put(ID, "b", b"1234").is_ok());
        assert_eq!(code(put(ID, "c", b"1")), "refused");
    }

    #[test]
    fn only_the_images_of_the_attachments_are_shown() {
        let (dir, places) = host();
        let show = |path: &Path| answer(&places, ID, READ, json!({"path": path}));
        let outside = dir.path().join("outside.png");
        fs::write(&outside, b"secret").expect("file");
        assert_eq!(code(show(&outside)), "refused", "no attachment yet");
        let root = places.data.join("exchange/attachments");
        let folder = root.join("operation-of-the-desktop");
        private_dir(&folder).expect("folder");
        fs::write(folder.join("01-a.PNG"), b"one").expect("file");
        assert_eq!(
            show(&folder.join("01-a.PNG")),
            Ok(json!("data:image/png;base64,b25l"))
        );

        symlink(&outside, folder.join("02-link.png")).expect("link");
        fs::write(folder.join("03-text.txt"), b"text").expect("file");
        for path in [
            outside.clone(),
            folder.join("02-link.png"),
            folder.join("../../../../outside.png"),
            folder.join("03-text.txt"),
            folder.join("missing.png"),
            root,
        ] {
            assert_eq!(code(show(&path)), "refused", "{}", path.display());
        }
        fs::create_dir(folder.join("folder.png")).expect("folder");
        assert_eq!(code(show(&folder.join("folder.png"))), "invalid");
        fs::write(folder.join("large.png"), vec![0; 5 * 1024 * 1024 + 1]).expect("file");
        assert_eq!(code(show(&folder.join("large.png"))), "invalid");
        assert_eq!(code(answer(&places, ID, READ, json!({}))), "invalid");
    }
}
