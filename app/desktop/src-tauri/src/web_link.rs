#[cfg(not(target_os = "android"))]
use std::process::Stdio;

fn destination(raw: &str) -> Result<tauri::Url, &'static str> {
    let invalid = "invalid";
    if raw.len() > 4096
        || !raw.starts_with("https://")
        || raw.starts_with("https:///")
        || raw.contains(['\\', '\0'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid);
    }
    let url = tauri::Url::parse(raw).map_err(|_| invalid)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid);
    }
    Ok(url)
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn open_web_link(
    url: String,
    shell: tauri::State<'_, crate::shell::phone::Shell>,
) -> Result<(), &'static str> {
    let target = destination(&url)?;
    shell.open(target.as_str()).await.map_err(|_| "unavailable")
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub async fn open_web_link(url: String) -> Result<(), &'static str> {
    let target = destination(&url)?;
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(target_os = "linux")]
    let opener = "/usr/bin/xdg-open";
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return Err("unavailable");

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let status = tokio::process::Command::new(opener)
            .arg(target.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .map_err(|_| "unavailable")?;
        if status.success() {
            Ok(())
        } else {
            Err("unavailable")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_https_links_without_credentials() {
        for url in [
            "https://github.com/org/project/pull/42#discussion_r32",
            "https://linear.app/acme/issue/PRD-19",
            "https://docs.example.org/a?q=1&b=2",
        ] {
            assert_eq!(destination(url).unwrap().as_str(), url);
        }
        for url in [
            "file:///tmp/x",
            "javascript:alert(1)",
            "--help",
            "//github.com",
            "https://user@example.com",
            "https:///example.com",
            "https://example.com\n",
            "https://example.com\\file",
            "http://example.com",
            "data:text/html,test",
        ] {
            assert!(destination(url).is_err());
        }
        assert!(destination(&format!("https://example.org/{}", "a".repeat(4096))).is_err());
    }
}
