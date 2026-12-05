use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use std::{ffi::OsString, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

use crate::MAX_RESPONSE_BYTES;

const RENDER_TIMEOUT: Duration = Duration::from_secs(25);

fn executable() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("BEALE_WEBFETCH_BROWSER") {
        let path = PathBuf::from(configured);
        return path.is_file().then_some(path);
    }
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for root in ["PROGRAMFILES", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(directory) = std::env::var_os(root) {
                let directory = PathBuf::from(directory);
                candidates.push(directory.join("Microsoft/Edge/Application/msedge.exe"));
                candidates.push(directory.join("Google/Chrome/Application/chrome.exe"));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            for name in [
                "chromium",
                "chromium-browser",
                "google-chrome",
                "google-chrome-stable",
                "microsoft-edge",
                "chrome",
                "msedge",
            ] {
                let name = if cfg!(windows) {
                    OsString::from(format!("{name}.exe"))
                } else {
                    OsString::from(name)
                };
                candidates.push(directory.join(name));
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub(super) async fn render(url: &Url) -> Result<String> {
    let browser = executable().context(
        "JavaScript rendering requires Chrome, Chromium, or Edge on the app server; install one or set BEALE_WEBFETCH_BROWSER",
    )?;
    let profile = tempfile::tempdir().context("create temporary browser profile")?;
    let mut command = Command::new(browser);
    command
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--disable-extensions")
        .arg("--disable-sync")
        .arg("--disable-background-networking")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--virtual-time-budget=8000")
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .arg("--dump-dom")
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().context("start headless browser")?;
    let stdout = child.stdout.take().context("browser stdout unavailable")?;
    let read = async {
        let mut bytes = Vec::new();
        stdout
            .take((MAX_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .context("read rendered page")?;
        Ok::<_, anyhow::Error>(bytes)
    };
    let bytes = match timeout(RENDER_TIMEOUT, read).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => {
            let _ = child.kill().await;
            return Err(error);
        }
        Err(_) => {
            let _ = child.kill().await;
            bail!("JavaScript rendering timed out");
        }
    };
    if bytes.len() > MAX_RESPONSE_BYTES {
        let _ = child.kill().await;
        bail!("rendered page is too large");
    }
    let status = match timeout(Duration::from_secs(2), child.wait()).await {
        Ok(status) => status.context("wait for headless browser")?,
        Err(_) => {
            let _ = child.kill().await;
            bail!("headless browser did not finish");
        }
    };
    ensure!(
        status.success(),
        "headless browser could not render the page"
    );
    ensure!(!bytes.is_empty(), "headless browser returned an empty page");
    let html = String::from_utf8_lossy(&bytes).into_owned();
    ensure!(
        !html.contains("chrome-error://chromewebdata")
            && !html.contains("edge-error://edgewebdata"),
        "headless browser could not load the page"
    );
    Ok(html)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires an installed browser and permission to launch it"]
    async fn renders_javascript_in_a_fresh_profile() {
        let url = Url::parse("data:text/html,%3Cdiv%20id%3D%22result%22%3EInitial%3C%2Fdiv%3E%3Cscript%3Edocument.getElementById(%22result%22).textContent%3D%22Rendered%22%3C%2Fscript%3E").unwrap();
        let html = render(&url).await.unwrap();
        assert!(html.contains(">Rendered</div>"));
    }
}
