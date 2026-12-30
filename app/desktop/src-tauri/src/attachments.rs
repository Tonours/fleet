//! Local staging and bounded image preview for prompt attachments.
//! Files are written inside `<fleet_data_dir>/exchange/attachments/<operation>/`
//! with strict size limits, filename sanitization, and path-traversal guards.

use crate::{Failure, Target};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(feature = "phone")]
use std::time::Duration;

const MAX_FILES: usize = 8;
const MAX_FILE_BYTES: usize = 15 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 30 * 1024 * 1024;
const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
/// A phone has no disk that the host reads: its bridge writes the files.
pub(crate) const SAVE: &str = "phone-attachment-save";
#[cfg(feature = "phone")]
pub(crate) const READ: &str = "phone-attachment-read";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachmentUpload {
    pub name: String,
    pub mime: String,
    pub data: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedAttachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub path: String,
}

pub fn save_attachments(
    target: Target,
    operation: &str,
    files: Vec<AttachmentUpload>,
) -> Result<Vec<SavedAttachment>, Failure> {
    if !matches!(target, Target::Local) {
        return Err(Failure::Refused);
    }
    #[cfg(feature = "phone")]
    if crate::phone::installed() {
        checked(operation, &files)?;
        let params = serde_json::json!({"operation": operation, "files": files});
        return crate::phone::attachment(SAVE, params, Duration::from_secs(210));
    }
    let root = attachments_root()?;
    save_attachments_in(&root, operation, files)
}

pub fn read_attachment_preview(path: &str) -> Result<String, Failure> {
    #[cfg(feature = "phone")]
    if crate::phone::installed() {
        let params = serde_json::json!({"path": path});
        return crate::phone::attachment(READ, params, crate::DEADLINE);
    }
    let root = attachments_root()?;
    read_attachment_preview_in(&root, path)
}

fn attachments_root() -> Result<PathBuf, Failure> {
    Ok(crate::local_data_dir()?
        .join("exchange")
        .join("attachments"))
}

fn valid_operation(op: &str) -> bool {
    !op.is_empty()
        && op.len() <= 100
        && op
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn sanitize_name(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.');
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let compact = cleaned.trim().replace(' ', "_");
    let capped: String = compact.chars().take(100).collect();
    if capped.is_empty() || capped == "." || capped == ".." {
        "fichier".to_string()
    } else {
        capped
    }
}

fn sanitize_mime(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .take(80)
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '.' | '+'))
        .collect();
    if clean.contains('/') {
        clean
    } else {
        "application/octet-stream".to_string()
    }
}

fn checked(
    operation: &str,
    files: &[AttachmentUpload],
) -> Result<Vec<(String, String, Vec<u8>)>, Failure> {
    if !valid_operation(operation) || files.is_empty() || files.len() > MAX_FILES {
        return Err(Failure::Rejected);
    }
    let mut decoded = Vec::with_capacity(files.len());
    let mut total = 0usize;
    for file in files {
        let bytes = decode_base64(&file.data).ok_or(Failure::Invalid)?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Failure::TooLarge);
        }
        total = total.saturating_add(bytes.len());
        if total > MAX_TOTAL_BYTES {
            return Err(Failure::TooLarge);
        }
        decoded.push((sanitize_name(&file.name), sanitize_mime(&file.mime), bytes));
    }
    Ok(decoded)
}

fn save_attachments_in(
    root: &Path,
    operation: &str,
    files: Vec<AttachmentUpload>,
) -> Result<Vec<SavedAttachment>, Failure> {
    let decoded = checked(operation, &files)?;
    let op_dir = root.join(operation);
    fs::create_dir_all(&op_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
        let _ = fs::set_permissions(&op_dir, fs::Permissions::from_mode(0o700));
    }

    let mut saved = Vec::with_capacity(decoded.len());
    for (idx, (name, mime, bytes)) in decoded.into_iter().enumerate() {
        let filename = format!("{:02}-{name}", idx + 1);
        let dest = op_dir.join(&filename);
        fs::write(&dest, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
        }
        saved.push(SavedAttachment {
            name,
            mime,
            size: bytes.len() as u64,
            path: dest.to_string_lossy().into_owned(),
        });
    }
    Ok(saved)
}

fn read_attachment_preview_in(root: &Path, path: &str) -> Result<String, Failure> {
    let canonical_root = fs::canonicalize(root).map_err(|_| Failure::Refused)?;
    let canonical_target = fs::canonicalize(path).map_err(|_| Failure::Refused)?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(Failure::Refused);
    }
    let ext = canonical_target
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return Err(Failure::Refused),
    };
    let meta = fs::metadata(&canonical_target)?;
    if !meta.is_file() || meta.len() as usize > MAX_PREVIEW_BYTES {
        return Err(Failure::TooLarge);
    }
    let bytes = fs::read(&canonical_target)?;
    Ok(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

pub(crate) fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut len = 0usize;
    let mut pad = 0usize;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            if pad >= 2 || len + pad >= 4 {
                return None;
            }
            pad += 1;
            continue;
        }
        if pad > 0 {
            return None;
        }
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf[len] = val;
        len += 1;
        if len == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
            out.push((buf[2] << 6) | buf[3]);
            len = 0;
        }
    }
    match (len, pad) {
        (0, 0) => Some(out),
        (2, 2) | (2, 0) => {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            Some(out)
        }
        (3, 1) | (3, 0) => {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
            Some(out)
        }
        _ => None,
    }
}

pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_sanitized_attachments_and_reads_image_preview_within_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("attachments");
        let png = b"\x89PNG\r\n\x1a\nhello";
        let saved = save_attachments_in(
            &root,
            "op-123",
            vec![AttachmentUpload {
                name: "../../écran capture.png".into(),
                mime: "image/png".into(),
                data: encode_base64(png),
            }],
        )
        .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, "_cran_capture.png");
        assert_eq!(saved[0].size, png.len() as u64);
        assert!(saved[0].path.ends_with("op-123/01-_cran_capture.png"));

        let data_url = read_attachment_preview_in(&root, &saved[0].path).unwrap();
        assert_eq!(
            data_url,
            format!("data:image/png;base64,{}", encode_base64(png))
        );

        // Path outside attachments root must be refused.
        let outside = tmp.path().join("secret.png");
        fs::write(&outside, png).unwrap();
        assert_eq!(
            read_attachment_preview_in(&root, &outside.to_string_lossy()),
            Err(Failure::Refused)
        );
    }

    #[test]
    fn rejects_invalid_operations_and_non_local_targets() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("attachments");
        assert_eq!(
            save_attachments_in(
                &root,
                "../escape",
                vec![AttachmentUpload {
                    name: "a.txt".into(),
                    mime: "text/plain".into(),
                    data: encode_base64(b"hi"),
                }],
            ),
            Err(Failure::Rejected)
        );
        assert_eq!(
            save_attachments(
                Target::MacbookWork,
                "op-1",
                vec![AttachmentUpload {
                    name: "a.txt".into(),
                    mime: "text/plain".into(),
                    data: encode_base64(b"hi"),
                }],
            ),
            Err(Failure::Refused)
        );
    }
}
