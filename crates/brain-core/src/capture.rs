use crate::{Job, NodeId, Store};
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

const MAX_DOWNLOAD: u64 = 25 * 1024 * 1024;
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff", "tif"];

/// The file extension for a downloaded image: the response's content type wins,
/// then the url's own extension.
fn image_ext(content_type: Option<&str>, url: &str) -> Option<&'static str> {
    let by_type = content_type.and_then(|t| {
        let t = t.split(';').next()?.trim().to_ascii_lowercase();
        Some(match t.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "image/heic" | "image/heif" => "heic",
            "image/bmp" => "bmp",
            "image/tiff" => "tiff",
            _ => return None,
        })
    });
    by_type.or_else(|| {
        let path = url.split(['?', '#']).next()?;
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        IMAGE_EXTS.iter().find(|e| **e == ext).copied()
    })
}

/// Fetches `url` into `shots/{id}.{ext}`; the extension comes from what the server sent.
fn download_image(url: &str, store: &Store, id: &NodeId) -> Result<PathBuf> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) brainstorm")
        .call()?;
    let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let ext = image_ext(content_type.as_deref(), url).context("not a supported image type")?;
    let bytes = response.body_mut().with_config().limit(MAX_DOWNLOAD).read_to_vec()?;
    let out = store.shot_path(id, ext);
    std::fs::write(&out, bytes)?;
    Ok(out)
}

/// Renders a Quick Look preview of `src` into a PNG at `out`.
fn thumbnail(src: &Path, out: &Path) -> Result<()> {
    if !src.is_file() {
        bail!("file is missing");
    }
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let scratch = std::env::temp_dir().join(format!("brain-ql-{stem}"));
    let rendered = (|| {
        std::fs::create_dir_all(&scratch)?;
        let output = Command::new("/usr/bin/qlmanage")
            .args(["-t", "-s", "800", "-o"])
            .arg(&scratch)
            .arg(src)
            .output()
            .context("running qlmanage")?;
        let png = std::fs::read_dir(&scratch)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "png"));
        match png {
            Some(png) => Ok(std::fs::copy(png, out).map(drop)?),
            None => bail!("no preview ({})", output.status),
        }
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    rendered
}

/// Drains every claimable capture, then returns. Call it from a background
/// thread whenever a node may have been added; concurrent workers are safe.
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
            Job::Download(url) => (download_image(&url, &store, &id).map_err(|e| e.to_string()), None),
            Job::Thumbnail(src) => {
                let out = store.shot_path(&id, "png");
                (thumbnail(&src, &out).map(|()| out).map_err(|e| e.to_string()), None)
            }
        };
        store.finish_capture(&id, shot, title.as_deref())?;
        done += 1;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NodeKind, Shot, test_support::png};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn the_content_type_picks_the_extension_before_the_url_does() {
        assert_eq!(image_ext(Some("image/jpeg; charset=binary"), "https://x.com/a.png"), Some("jpg"));
        assert_eq!(image_ext(Some("application/octet-stream"), "https://x.com/a/cat.WEBP?w=2#top"), Some("webp"));
        assert_eq!(image_ext(None, "https://x.com/a"), None);
        assert_eq!(image_ext(Some("text/html"), "https://x.com/page.html"), None);
    }

    /// Serves `body` as `content_type` to the first request and returns the url.
    fn serve_once(content_type: &'static str, body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/cat", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let _ = conn.read(&mut [0; 1024]).unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            conn.write_all(head.as_bytes()).unwrap();
            conn.write_all(&body).unwrap();
        });
        url
    }

    #[test]
    fn the_worker_downloads_an_image_url_and_reads_its_aspect() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let url = serve_once("image/png", png(3, 2));
        let node = store.create_image_url(&url, None).unwrap();

        assert_eq!(run_capture_worker(dir.path()).unwrap(), 1);
        let path = dir.path().join("shots").join(format!("{}.png", node.id));
        assert_eq!(store.node(&node.id).unwrap().unwrap().kind, NodeKind::Image {
            url: Some(url),
            shot: Shot::Ready { path, aspect: 1.5 },
        });
    }

    #[test]
    fn a_download_that_is_not_an_image_fails_the_node() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let node = store.create_image_url(&serve_once("text/html", b"<html>".to_vec()), None).unwrap();

        run_capture_worker(dir.path()).unwrap();
        let NodeKind::Image { shot, .. } = store.node(&node.id).unwrap().unwrap().kind else { panic!() };
        assert_eq!(shot, Shot::Failed { error: "not a supported image type".into() });
    }

    /// Needs macOS Quick Look, which takes a couple of seconds per file.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn the_worker_thumbnails_a_text_file_and_a_pdf_with_quick_look() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "Second brain\nsome notes worth previewing\n").unwrap();
        let pdf = dir.path().join("doc.pdf");
        std::fs::write(&pdf, MINIMAL_PDF).unwrap();
        let nodes = [text, pdf].map(|p| store.create_file(&p, None).unwrap());

        assert_eq!(run_capture_worker(dir.path()).unwrap(), 2);
        for node in nodes {
            let NodeKind::File { shot: Shot::Ready { path, aspect }, .. } = store.node(&node.id).unwrap().unwrap().kind else {
                panic!("{:?}", store.node(&node.id).unwrap().unwrap().kind)
            };
            assert_eq!(path, dir.path().join("shots").join(format!("{}.png", node.id)));
            assert!(std::fs::metadata(&path).unwrap().len() > 0);
            assert!(aspect > 0.1 && aspect < 10.0, "{aspect}");
            assert_eq!(&std::fs::read(&path).unwrap()[1..4], b"PNG");
        }
    }

    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn a_missing_file_fails_its_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let doc = dir.path().join("gone.txt");
        std::fs::write(&doc, "x").unwrap();
        let node = store.create_file(&doc, None).unwrap();
        std::fs::remove_file(&doc).unwrap();

        run_capture_worker(dir.path()).unwrap();
        let NodeKind::File { shot, .. } = store.node(&node.id).unwrap().unwrap().kind else { panic!() };
        assert_eq!(shot, Shot::Failed { error: "file is missing".into() });
    }

    const MINIMAL_PDF: &str = "%PDF-1.1
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj
4 0 obj<</Length 44>>stream
BT /F1 24 Tf 40 300 Td (Hello brain) Tj ET
endstream
endobj
5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj
trailer<</Root 1 0 R/Size 6>>
%%EOF
";
}
