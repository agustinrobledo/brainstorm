use crate::{Job, Store};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CHROME_CANDIDATES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "google-chrome",
    "chromium",
];

fn chrome() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("BRAIN_CHROME") {
        return Ok(p.into());
    }
    CHROME_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_absolute() && p.exists() || !p.is_absolute() && which(p))
        .context("no Chrome/Chromium found; set BRAIN_CHROME")
}

fn which(bin: &Path) -> bool {
    Command::new("which").arg(bin).output().is_ok_and(|o| o.status.success())
}

/// Renders `url` with headless Chrome into a 1280x800 PNG at `out`.
pub fn capture_page(url: &str, out: &Path) -> Result<()> {
    let tmp = out.with_extension("tmp.png");
    // One profile per capture: concurrent Chromes on one profile exit with code 21.
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let profile = std::env::temp_dir().join(format!("brain-chrome-{stem}"));
    let output = Command::new(chrome()?)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
            "--window-size=1280,800",
            "--virtual-time-budget=6000",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--screenshot={}", tmp.display()))
        .arg(url)
        .output();
    let _ = std::fs::remove_dir_all(&profile);
    let output = output?;
    if !tmp.exists() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        match stderr.lines().find_map(|l| l.split("Page load failed: ").nth(1)) {
            Some(reason) => bail!("page load failed: {reason}"),
            None => bail!("chrome produced no screenshot ({})", output.status),
        }
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Best effort: the page's `<title>`, HTML entities lightly decoded.
pub fn fetch_title(url: &str) -> Option<String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .new_agent();
    let html = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) brainstorm")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_string()
        .ok()?;
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let start = start + lower[start..].find('>')? + 1;
    let end = start + lower[start..].find("</title>")?;
    let title = html[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    (!title.is_empty()).then_some(title)
}

/// Drains every claimable capture, then returns. Call it from a background
/// thread whenever a link may have been added; concurrent workers are safe.
pub fn run_capture_worker(dir: &Path) -> Result<usize> {
    let store = Store::open(dir)?;
    let mut done = 0;
    while let Some((id, job)) = store.claim_capture()? {
        let (shot, title) = match job {
            Job::Screenshot(url) => {
                let out = store.shot_path(&id, "png");
                let shot = capture_page(&url, &out).map(|()| out).map_err(|e| e.to_string());
                (shot, fetch_title(&url))
            }
            Job::Download(_) | Job::Thumbnail(_) => (Err("unsupported".to_owned()), None),
        };
        store.finish_capture(&id, shot, title.as_deref())?;
        done += 1;
    }
    Ok(done)
}
