use crate::process::command;
use crate::{Job, NodeId, Store};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(not(windows))]
fn chrome_candidates() -> Vec<PathBuf> {
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "google-chrome",
        "chromium",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

/// Every browser's usual install spots. Edge ships with Windows, so one is always found.
#[cfg(windows)]
fn chrome_candidates() -> Vec<PathBuf> {
    const BROWSERS: &[&str] = &[
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Microsoft\Edge\Application\msedge.exe",
    ];
    let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(|key| std::env::var_os(key))
        .map(PathBuf::from)
        .collect();
    BROWSERS.iter().flat_map(|browser| roots.iter().map(move |root| root.join(browser))).collect()
}

pub(crate) fn chrome() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("BRAIN_CHROME") {
        return Ok(p.into());
    }
    chrome_candidates()
        .into_iter()
        .find(|p| p.is_absolute() && p.exists() || !p.is_absolute() && which(p))
        .context("no Chrome/Chromium found; set BRAIN_CHROME")
}

fn which(bin: &Path) -> bool {
    command("which").arg(bin).output().is_ok_and(|o| o.status.success())
}

/// Renders `url` with headless Chrome into a 1280x800 PNG at `out`.
pub fn capture_page(url: &str, out: &Path) -> Result<()> {
    let tmp = out.with_extension("tmp.png");
    // One profile per capture: concurrent Chromes on one profile exit with code 21.
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let profile = std::env::temp_dir().join(format!("brain-chrome-{stem}"));
    let output = command(chrome()?)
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

/// What a link points at, decided once from its URL. Each kind is captured
/// its own way: a page is screenshotted, the others have a better picture or
/// none worth taking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Page,
    YouTube { id: String },
    /// An x.com or twitter.com status, which is a login wall to a browser.
    Tweet,
    Pdf,
}

impl Source {
    pub fn of(url: &str) -> Self {
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let rest = rest.split('#').next().unwrap_or(rest);
        let (target, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (host, path) = target.split_once('/').unwrap_or((target, ""));
        let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
        let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host);
        let segments: Vec<&str> = path.split('/').collect();
        let video = |id: Option<&str>| {
            id.filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map(|id| Self::YouTube { id: id.to_owned() })
        };
        let found = match (host, segments.as_slice()) {
            ("youtube.com", ["watch", ..]) => video(query.split('&').find_map(|p| p.strip_prefix("v="))),
            ("youtube.com", ["shorts", id, ..]) => video(Some(id)),
            ("youtu.be", [id, ..]) => video(Some(id)),
            ("x.com" | "twitter.com", [_, "status", n, ..]) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
                Some(Self::Tweet)
            }
            _ => None,
        };
        found.unwrap_or_else(|| if path.to_ascii_lowercase().ends_with(".pdf") { Self::Pdf } else { Self::Page })
    }
}

/// What reading a page gave: either part can be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub title: Option<String>,
    pub text: Option<String>,
}

const PAGE_LIMIT: u64 = 2 * 1024 * 1024;
const OEMBED_LIMIT: u64 = 64 * 1024;
/// Readable text kept per node: enough to search and to read, bounded for the index.
const MAX_CONTENT: usize = 200_000;

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).build().new_agent()
}

fn fetch_text(url: &str, secs: u64, limit: u64) -> Result<String> {
    let text = agent(secs)
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) brainstorm")
        .call()?
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()?;
    Ok(text)
}

/// What a page's URL served: a path does not say, the Content-Type does.
enum Document {
    Html(String),
    Pdf(Vec<u8>),
}

fn fetch_document(url: &str) -> Result<Document> {
    let mut response = agent(30).get(url).header("User-Agent", "Mozilla/5.0 (Macintosh) brainstorm").call()?;
    let pdf = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("application/pdf"));
    let body = response.body_mut().with_config();
    Ok(if pdf {
        Document::Pdf(body.limit(MAX_DOWNLOAD).read_to_vec()?)
    } else {
        Document::Html(body.limit(PAGE_LIMIT).read_to_string()?)
    })
}

/// Best effort, from one fetch: the page's `<title>` and its readable text.
pub fn fetch_page(url: &str) -> Page {
    match fetch_document(url) {
        Ok(Document::Html(html)) => parse_page(&html),
        _ => Page::default(),
    }
}

fn parse_page(html: &str) -> Page {
    let lower = html.to_ascii_lowercase();
    let title = (|| {
        let start = lower.find("<title")?;
        let start = start + lower[start..].find('>')? + 1;
        let end = start + lower[start..].find("</title>")?;
        Some(decode_entities(&html[start..end]).split_whitespace().collect::<Vec<_>>().join(" "))
    })();
    let text = readable_text(html);
    Page { title: title.filter(|t| !t.is_empty()), text: Some(text).filter(|t| !t.is_empty()) }
}

/// Elements that are page furniture, not the page: dropped with their contents.
const FURNITURE: [&str; 9] = ["script", "style", "noscript", "nav", "header", "footer", "aside", "svg", "form"];
const BLOCKS: [&str; 26] = [
    "p", "div", "br", "li", "ul", "ol", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "table", "section", "article",
    "main", "blockquote", "pre", "hr", "dt", "dd", "dl", "figure", "figcaption", "body",
];

/// The text a reader would read: the first of `<article>`, `<main>` and
/// `<body>` that holds any (the whole input when there is none), without
/// furniture, one line per block, whitespace collapsed, capped.
pub fn readable_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    for tag in ["article", "main", "body"] {
        let Some(start) = open_tag(&lower, tag, 0) else { continue };
        let start = lower[start..].find('>').map_or(lower.len(), |i| start + i + 1);
        let end = lower.rfind(&format!("</{tag}")).filter(|end| *end >= start).unwrap_or(lower.len());
        let text = strip_tags(&html[start..end]);
        if !text.is_empty() {
            return text;
        }
    }
    strip_tags(html)
}

/// Where `<tag` opens at or after `from`, not a longer name that starts alike.
fn open_tag(lower: &str, tag: &str, from: usize) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut at = from;
    while let Some(i) = lower[at..].find(&needle).map(|i| at + i) {
        let after = lower.as_bytes().get(i + needle.len());
        if after.is_none_or(|b| !b.is_ascii_alphanumeric()) {
            return Some(i);
        }
        at = i + needle.len();
    }
    None
}

fn strip_tags(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut at = 0;
    while at < html.len() {
        let Some(lt) = html[at..].find('<').map(|i| at + i) else {
            out.push_str(&flat(&decode_entities(&html[at..])));
            break;
        };
        out.push_str(&flat(&decode_entities(&html[at..lt])));
        let next = html.as_bytes().get(lt + 1).copied().unwrap_or(b' ');
        if !(next.is_ascii_alphabetic() || next == b'/' || next == b'!') {
            out.push('<');
            at = lt + 1;
            continue;
        }
        if html[lt..].starts_with("<!--") {
            at = html[lt + 4..].find("-->").map_or(html.len(), |i| lt + 4 + i + 3);
            continue;
        }
        let Some(gt) = html[lt..].find('>').map(|i| lt + i) else { break };
        at = gt + 1;
        let tag = &lower[lt + 1..gt];
        let name = tag.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
        let opens = !tag.starts_with('/') && !tag.ends_with('/');
        if opens && FURNITURE.contains(&name) {
            at = after_element(&lower, name, at).unwrap_or(html.len());
        } else if opens && !VOID.contains(&name) && is_hidden(tag) && let Some(end) = after_element(&lower, name, at) {
            at = end;
        } else if BLOCKS.contains(&name) {
            out.push('\n');
        }
    }
    tidy(&out)
}

/// Elements with no content or close tag.
const VOID: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Whether an open tag (lowercased, without its brackets) hides its element.
fn is_hidden(tag: &str) -> bool {
    tag.split_whitespace().skip(1).any(|a| a == "hidden" || a.starts_with("hidden="))
        || tag.replace(' ', "").contains("display:none")
}

/// Where the element `name`, whose open tag ends at `from`, ends; `None` when
/// it is never closed. A script or style runs to its first close tag, since
/// its text may hold tags of its own.
fn after_element(lower: &str, name: &str, from: usize) -> Option<usize> {
    let close = format!("</{name}");
    let nests = !matches!(name, "script" | "style" | "noscript");
    let mut depth = 1;
    let mut at = from;
    while let Some(i) = lower[at..].find('<').map(|i| at + i) {
        at = i + 1;
        if lower[i..].starts_with(&close) {
            depth -= 1;
            if depth == 0 {
                return Some(lower[i..].find('>').map_or(lower.len(), |j| i + j + 1));
            }
        } else if nests && open_tag(lower, name, i) == Some(i) && !lower[i..].split('>').next().is_some_and(|t| t.ends_with('/')) {
            depth += 1;
        }
    }
    None
}

/// Newlines inside source text are spaces; only block tags break lines.
fn flat(text: &str) -> String {
    text.replace(['\n', '\r', '\t'], " ")
}

/// Lines trimmed with their inner whitespace collapsed, blank lines dropped, capped.
fn tidy(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let mut tidy = lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    if let Some((cut, _)) = tidy.char_indices().nth(MAX_CONTENT) {
        tidy.truncate(cut);
    }
    tidy
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let decoded = rest[1..].find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..1 + end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "mdash" => '\u{2014}',
                "ndash" => '\u{2013}',
                "hellip" => '\u{2026}',
                "lsquo" => '\u{2018}',
                "rsquo" => '\u{2019}',
                "ldquo" => '\u{201C}',
                "rdquo" => '\u{201D}',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end + 2))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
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

/// The response body of `url`, with its content type.
fn download(url: &str) -> Result<(Option<String>, Vec<u8>)> {
    let mut response = agent(30).get(url).header("User-Agent", "Mozilla/5.0 (Macintosh) brainstorm").call()?;
    let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_owned);
    Ok((content_type, response.body_mut().with_config().limit(MAX_DOWNLOAD).read_to_vec()?))
}

/// Fetches `url` into `shots/{id}.{ext}`; the extension comes from what the server sent.
fn download_image(url: &str, store: &Store, id: &NodeId) -> Result<PathBuf> {
    let (content_type, bytes) = download(url)?;
    let ext = image_ext(content_type.as_deref(), url).context("not a supported image type")?;
    let out = store.shot_path(id, ext);
    std::fs::write(&out, bytes)?;
    Ok(out)
}

/// Fetches the PDF at `url` into `out`. Servers label PDFs carelessly, so the file's own header decides.
fn download_pdf(url: &str, out: &Path) -> Result<()> {
    save_pdf(&download(url)?.1, out)
}

fn save_pdf(bytes: &[u8], out: &Path) -> Result<()> {
    if !bytes.starts_with(b"%PDF") {
        bail!("not a PDF");
    }
    Ok(std::fs::write(out, bytes)?)
}

/// A preview of `src` as a PNG at `out`, or `None` where the platform draws
/// none: only macOS has Quick Look.
fn thumbnail(src: &Path, out: &Path) -> Result<Option<PathBuf>> {
    if !src.is_file() {
        bail!("file is missing");
    }
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    quick_look(src, out).map(|()| Some(out.to_path_buf()))
}

/// Renders a Quick Look preview of `src` into a PNG at `out`.
fn quick_look(src: &Path, out: &Path) -> Result<()> {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let scratch = std::env::temp_dir().join(format!("brain-ql-{stem}"));
    let rendered = (|| {
        std::fs::create_dir_all(&scratch)?;
        let output = command("/usr/bin/qlmanage")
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

/// The hosts the extras come from, swappable so tests never touch the internet.
struct Services<'a> {
    youtube: &'a str,
    youtube_images: &'a str,
    twitter: &'a str,
}

const LIVE: Services = Services {
    youtube: "https://www.youtube.com",
    youtube_images: "https://i.ytimg.com",
    twitter: "https://publish.twitter.com",
};

/// What a capture came to. Only a failed picture fails the node: a title or
/// text that could not be read is just missing.
struct Captured {
    picture: std::result::Result<Option<PathBuf>, String>,
    title: Option<String>,
    content: Option<String>,
    /// The link turned out to be a PDF, whatever its URL looks like.
    pdf: bool,
}

impl Captured {
    fn of(picture: Result<PathBuf>) -> Self {
        Self { picture: picture.map(Some).map_err(|e| e.to_string()), title: None, content: None, pdf: false }
    }
}

#[derive(serde::Deserialize)]
struct OEmbed {
    title: Option<String>,
    author_name: Option<String>,
    html: Option<String>,
}

fn oembed(endpoint: &str, url: &str, extra: &str) -> Result<OEmbed> {
    let json = fetch_text(&format!("{endpoint}?url={}{extra}", percent_encode(url)), 8, OEMBED_LIMIT)?;
    Ok(serde_json::from_str(&json)?)
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The words of a tweet: the first paragraph of its oEmbed html.
fn tweet_text(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = open_tag(&lower, "p", 0)?;
    let start = start + lower[start..].find('>')? + 1;
    let end = start + lower[start..].find("</p>")?;
    Some(readable_text(&html[start..end])).filter(|t| !t.is_empty())
}

/// The text of the PDF at `path`, read by macOS PDFKit through a JXA script.
/// Elsewhere a PDF is searched by its title only.
fn pdf_text(path: &Path) -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    const SCRIPT: &str = "function run(argv) { ObjC.import('PDFKit'); \
        const doc = $.PDFDocument.alloc.initWithURL($.NSURL.fileURLWithPath(argv[0])); \
        return doc.isNil() ? '' : ObjC.unwrap(doc.string); }";
    let output = command("/usr/bin/osascript").args(["-l", "JavaScript", "-e", SCRIPT]).arg(path).output().ok()?;
    let text = tidy(&String::from_utf8_lossy(&output.stdout));
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// The video's still at its own 16:9 shape: the largest size, which older or
/// small videos lack, then the medium one. (`hqdefault` is 4:3 with black bars.)
fn youtube_picture(video: &str, store: &Store, id: &NodeId, services: &Services) -> Result<PathBuf> {
    let size = |name: &str| download_image(&format!("{}/vi/{video}/{name}.jpg", services.youtube_images), store, id);
    size("maxresdefault").or_else(|_| size("mqdefault"))
}

fn capture_link(url: &str, store: &Store, id: &NodeId, services: &Services) -> Captured {
    match Source::of(url) {
        Source::Page => match fetch_document(url) {
            Ok(Document::Pdf(bytes)) => capture_pdf(store, id, save_pdf(&bytes, &store.shot_path(id, "pdf"))),
            fetched => {
                let page = match fetched {
                    Ok(Document::Html(html)) => parse_page(&html),
                    _ => Page::default(),
                };
                let out = store.shot_path(id, "png");
                let picture = capture_page(url, &out).map(|()| out);
                Captured { title: page.title, content: page.text, ..Captured::of(picture) }
            }
        },
        Source::YouTube { id: video } => {
            let picture = youtube_picture(&video, store, id, services);
            let video = oembed(&format!("{}/oembed", services.youtube), url, "&format=json").ok();
            Captured {
                title: video.as_ref().and_then(|v| v.title.clone()),
                content: video.and_then(|v| v.author_name).map(|author| format!("Video by {author}")),
                ..Captured::of(picture)
            }
        }
        Source::Tweet => match oembed(&format!("{}/oembed", services.twitter), url, "&omit_script=true") {
            Ok(tweet) => Captured {
                picture: Ok(None),
                title: tweet.author_name.map(|author| format!("{author} on X")),
                content: tweet.html.as_deref().and_then(tweet_text),
                pdf: false,
            },
            Err(e) => Captured::of(Err(e.context("tweet unavailable"))),
        },
        Source::Pdf => capture_pdf(store, id, download_pdf(url, &store.shot_path(id, "pdf"))),
    }
}

/// A PDF link once its file has been saved (or not, per `saved`): the first
/// page as the picture and the text from the file.
fn capture_pdf(store: &Store, id: &NodeId, saved: Result<()>) -> Captured {
    let pdf = store.shot_path(id, "pdf");
    let png = store.shot_path(id, "png");
    let picture = saved.and_then(|()| thumbnail(&pdf, &png));
    Captured {
        picture: picture.map_err(|e| e.to_string()),
        title: None,
        content: pdf.is_file().then(|| pdf_text(&pdf)).flatten(),
        pdf: true,
    }
}

fn capture_file(src: &Path, store: &Store, id: &NodeId) -> Captured {
    let out = store.shot_path(id, "png");
    let is_pdf = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let content = is_pdf.then(|| pdf_text(src)).flatten();
    Captured { picture: thumbnail(src, &out).map_err(|e| e.to_string()), title: None, content, pdf: false }
}

/// Drains every claimable capture, then returns. Call it from a background
/// thread whenever a node may have been added; concurrent workers are safe.
pub fn run_capture_worker(dir: &Path) -> Result<usize> {
    drain(dir, &LIVE)
}

fn drain(dir: &Path, services: &Services) -> Result<usize> {
    let store = Store::open(dir)?;
    let mut done = 0;
    while let Some((id, job)) = store.claim_capture()? {
        let captured = match job {
            Job::Screenshot(url) => {
                let captured = capture_link(&url, &store, &id, services);
                store.set_pdf(&id, captured.pdf)?;
                captured
            }
            Job::Download(url) => Captured::of(download_image(&url, &store, &id)),
            Job::Thumbnail(src) => capture_file(&src, &store, &id),
        };
        store.finish_capture(&id, captured.picture, captured.title.as_deref(), captured.content.as_deref())?;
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

    #[test]
    fn urls_are_told_apart_by_what_they_point_at() {
        let youtube = |id: &str| Source::YouTube { id: id.into() };
        assert_eq!(Source::of("https://www.youtube.com/watch?v=dQw4w9WgXcQ"), youtube("dQw4w9WgXcQ"));
        assert_eq!(Source::of("https://youtube.com/watch?list=PL1&v=dQw4w9WgXcQ&t=9s"), youtube("dQw4w9WgXcQ"));
        assert_eq!(Source::of("https://m.youtube.com/watch?v=abc-_123"), youtube("abc-_123"));
        assert_eq!(Source::of("https://youtu.be/dQw4w9WgXcQ?t=42"), youtube("dQw4w9WgXcQ"));
        assert_eq!(Source::of("https://www.youtube.com/shorts/Zt9_aB-1c2d"), youtube("Zt9_aB-1c2d"));
        assert_eq!(Source::of("https://www.youtube.com/"), Source::Page);
        assert_eq!(Source::of("https://www.youtube.com/watch"), Source::Page);
        assert_eq!(Source::of("https://www.youtube.com/@someone/videos"), Source::Page);

        assert_eq!(Source::of("https://x.com/jack/status/20"), Source::Tweet);
        assert_eq!(Source::of("https://twitter.com/jack/status/20?s=46"), Source::Tweet);
        assert_eq!(Source::of("https://mobile.twitter.com/jack/status/20"), Source::Page);
        assert_eq!(Source::of("https://x.com/jack"), Source::Page);
        assert_eq!(Source::of("https://x.com/jack/status/abc"), Source::Page);
        assert_eq!(Source::of("https://notx.com/jack/status/20"), Source::Page);

        assert_eq!(Source::of("https://arxiv.org/pdf/1706.03762.pdf"), Source::Pdf);
        assert_eq!(Source::of("https://example.com/Paper.PDF?download=1#page=2"), Source::Pdf);
        assert_eq!(Source::of("https://example.com/pdf"), Source::Page);
        assert_eq!(Source::of("https://example.com/a?file=x.pdf"), Source::Page);
        assert_eq!(Source::of("https://example.com/article"), Source::Page);
    }

    #[test]
    fn readable_text_prefers_the_article_and_drops_the_furniture() {
        let html = "<html><head><title>T</title><style>p { color: red }</style></head><body>
            <header>Site name</header><nav><a href=/>Home</a></nav>
            <p>Outside the article</p>
            <article><h1>Heading</h1><p>First <b>bold</b> paragraph.</p><aside>Related</aside>
              <script>if (a < b) { document.write('<p>nope</p>') }</script>
              <p>Second   paragraph
              over two lines.</p><form><input value=x>Search</form></article>
            <footer>Copyright</footer></body></html>";
        assert_eq!(readable_text(html), "Heading\nFirst bold paragraph.\nSecond paragraph over two lines.");
    }

    #[test]
    fn readable_text_falls_back_from_article_to_main_to_body_to_the_whole_input() {
        assert_eq!(readable_text("<body><main><p>In main</p></main><p>Out</p></body>"), "In main");
        assert_eq!(readable_text("<article></article><body><p>In body</p><br>after</body>"), "In body\nafter");
        assert_eq!(readable_text("<p>A tweet</p>"), "A tweet");
        assert_eq!(readable_text("<body><nav>only furniture</nav></body>"), "");
    }

    #[test]
    fn readable_text_decodes_entities_once_and_keeps_stray_angle_brackets() {
        let html = "<body><p>Fish &amp; chips &lt;3 &#39;quoted&#39; &#x41;&nbsp;B &amp;lt; &bogus; 1 < 2</p><!-- <p>hidden</p> --></body>";
        assert_eq!(readable_text(html), "Fish & chips <3 'quoted' A B &lt; &bogus; 1 < 2");
    }

    #[test]
    fn readable_text_skips_hidden_elements_but_not_an_unclosed_one() {
        let html = "<body><p>Shown</p><span style=\"display: none\">{{Cite web}}</span><div hidden><p>Secret</p></div><input hidden><p>Also shown</p><p hidden>unclosed</body>";
        assert_eq!(readable_text(html), "Shown\nAlso shown\nunclosed");
    }

    #[test]
    fn readable_text_is_capped() {
        let html = format!("<body><p>{}</p></body>", "é".repeat(MAX_CONTENT + 50));
        assert_eq!(readable_text(&html).chars().count(), MAX_CONTENT);
    }

    #[test]
    fn a_page_gives_its_title_and_its_text_from_one_document() {
        let page = parse_page("<html><head><title>\n  Tom &amp;  Jerry </title></head><body><p>Cat chases mouse</p></body></html>");
        assert_eq!(page, Page { title: Some("Tom & Jerry".into()), text: Some("Cat chases mouse".into()) });
        assert_eq!(parse_page("<body></body>"), Page::default());
    }

    #[test]
    fn a_tweets_words_are_the_first_paragraph_of_its_embed() {
        let html = r#"<blockquote class="twitter-tweet"><p lang="en" dir="ltr">just setting up my twttr<br>and a &amp; b <a href="https://t.co/x">pic.twitter.com/x</a></p>&mdash; jack (@jack) <a href="https://twitter.com/jack/status/20">March 21, 2006</a></blockquote>"#;
        assert_eq!(tweet_text(html).as_deref(), Some("just setting up my twttr\nand a & b pic.twitter.com/x"));
        assert_eq!(tweet_text("<blockquote>no paragraph</blockquote>"), None);
    }

    /// Answers every request for one of `routes` (path, content type, body),
    /// and 404 for the rest, until the test ends. Returns the base url.
    fn serve(routes: Vec<(&'static str, &'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { return };
                let mut buf = [0; 2048];
                let n = conn.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap_or("/").to_owned();
                let (status, content_type, body) = match routes.iter().find(|r| r.0 == path) {
                    Some((_, content_type, body)) => ("200 OK", *content_type, body.clone()),
                    None => ("404 Not Found", "text/plain", b"nope".to_vec()),
                };
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = conn.write_all(head.as_bytes());
                let _ = conn.write_all(&body);
            }
        });
        base
    }

    fn services(base: &str) -> Services<'_> {
        Services { youtube: base, youtube_images: base, twitter: base }
    }

    #[test]
    fn fetching_a_page_reads_its_title_and_text() {
        let html = "<title>Local page</title><body><p>Words only the page has</p></body>";
        let base = serve(vec![("/page", "text/html", html.as_bytes().to_vec())]);
        assert_eq!(
            fetch_page(&format!("{base}/page")),
            Page { title: Some("Local page".into()), text: Some("Words only the page has".into()) }
        );
        assert_eq!(fetch_page(&format!("{base}/gone")), Page::default());
    }

    #[test]
    fn a_youtube_link_gets_the_thumbnail_the_title_and_the_author_without_chrome() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let oembed = br#"{"title":"Never Gonna Give You Up","author_name":"Rick Astley","type":"video"}"#.to_vec();
        let base = serve(vec![("/vi/dQw4w9WgXcQ/maxresdefault.jpg", "image/jpeg", png(16, 9)), ("/oembed", "application/json", oembed)]);
        let node = store.create_link("https://www.youtube.com/watch?v=dQw4w9WgXcQ", None, "", None).unwrap();

        assert_eq!(drain(dir.path(), &services(&base)).unwrap(), 1);
        let node = store.node(&node.id).unwrap().unwrap();
        let path = dir.path().join("shots").join(format!("{}.jpg", node.id));
        assert_eq!(node.title, "Never Gonna Give You Up");
        assert_eq!(node.content.as_deref(), Some("Video by Rick Astley"));
        assert_eq!(node.body, "");
        assert_eq!(node.kind, NodeKind::Link {
            url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            shot: Shot::Ready { path, aspect: 16.0 / 9.0 },
        });
    }

    #[test]
    fn a_video_without_a_maxres_still_falls_back_to_the_medium_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![("/vi/abc123/mqdefault.jpg", "image/jpeg", png(16, 9))]);
        let node = store.create_link("https://youtu.be/abc123", None, "", None).unwrap();

        drain(dir.path(), &services(&base)).unwrap();
        let NodeKind::Link { shot, .. } = store.node(&node.id).unwrap().unwrap().kind else { panic!() };
        assert!(matches!(shot, Shot::Ready { aspect, .. } if aspect == 16.0 / 9.0), "{shot:?}");
    }

    #[test]
    fn a_youtube_link_whose_oembed_fails_keeps_its_picture_and_its_placeholder_title() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![("/vi/abc123/mqdefault.jpg", "image/jpeg", png(16, 9))]);
        let node = store.create_link("https://youtu.be/abc123", None, "", None).unwrap();

        drain(dir.path(), &services(&base)).unwrap();
        let node = store.node(&node.id).unwrap().unwrap();
        assert!(matches!(node.kind, NodeKind::Link { shot: Shot::Ready { .. }, .. }));
        assert_eq!((node.title.as_str(), node.content), ("youtu.be", None));
    }

    #[test]
    fn a_tweet_is_its_text_and_has_no_picture() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let oembed = serde_json::json!({
            "author_name": "jack",
            "html": "<blockquote class=\"twitter-tweet\"><p lang=\"en\">just setting up my twttr</p>&mdash; jack (@jack)</blockquote>",
        });
        let base = serve(vec![("/oembed", "application/json", oembed.to_string().into_bytes())]);
        let node = store.create_link("https://x.com/jack/status/20", None, "my note", None).unwrap();

        drain(dir.path(), &services(&base)).unwrap();
        let node = store.node(&node.id).unwrap().unwrap();
        assert_eq!(node.title, "jack on X");
        assert_eq!(node.content.as_deref(), Some("just setting up my twttr"));
        assert_eq!(node.body, "my note");
        assert_eq!(node.kind, NodeKind::Link { url: "https://x.com/jack/status/20".into(), shot: Shot::NoPicture });
        assert_eq!(store.search("twttr", 5).unwrap()[0].node.id, node.id, "the tweet's words are searchable");
    }

    #[test]
    fn a_tweet_that_cannot_be_read_fails_with_a_reason_the_user_can_retry() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![]);
        let node = store.create_link("https://x.com/jack/status/20", None, "", None).unwrap();

        drain(dir.path(), &services(&base)).unwrap();
        let NodeKind::Link { shot: Shot::Failed { error }, .. } = store.node(&node.id).unwrap().unwrap().kind else { panic!() };
        assert_eq!(error, "tweet unavailable");
    }

    #[test]
    fn a_pages_content_type_says_whether_it_is_a_pdf_whatever_its_path() {
        let base = serve(vec![
            ("/pdf/1706.03762", "application/pdf; charset=binary", MINIMAL_PDF.as_bytes().to_vec()),
            ("/article", "text/html", b"<title>T</title>".to_vec()),
        ]);
        assert!(matches!(fetch_document(&format!("{base}/pdf/1706.03762")), Ok(Document::Pdf(b)) if b.starts_with(b"%PDF")));
        assert!(matches!(fetch_document(&format!("{base}/article")), Ok(Document::Html(h)) if h.contains("<title>")));
    }

    #[test]
    fn a_page_served_as_a_pdf_is_a_pdf_link_and_a_bad_one_fails_as_such() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![("/pdf/1706.03762", "application/pdf", b"<html>login wall</html>".to_vec())]);
        let node = store.create_link(&format!("{base}/pdf/1706.03762"), None, "", None).unwrap();
        assert!(!node.pdf);

        drain(dir.path(), &services(&base)).unwrap();
        let node = store.node(&node.id).unwrap().unwrap();
        assert!(node.pdf, "the app tags it from this, not from the url");
        assert_eq!(node.kind, NodeKind::Link {
            url: format!("{base}/pdf/1706.03762"),
            shot: Shot::Failed { error: "not a PDF".into() },
        });
    }

    #[test]
    fn a_download_that_is_not_a_pdf_fails_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![("/paper.pdf", "application/pdf", b"<html>login wall</html>".to_vec())]);
        let node = store.create_link(&format!("{base}/paper.pdf"), None, "", None).unwrap();

        drain(dir.path(), &services(&base)).unwrap();
        let NodeKind::Link { shot, .. } = store.node(&node.id).unwrap().unwrap().kind else { panic!() };
        assert_eq!(shot, Shot::Failed { error: "not a PDF".into() });
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn pdfkit_reads_the_text_of_a_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("doc.pdf");
        std::fs::write(&pdf, MINIMAL_PDF).unwrap();
        assert_eq!(pdf_text(&pdf).as_deref(), Some("Hello brain"));
        assert_eq!(pdf_text(&dir.path().join("gone.pdf")), None);
    }

    /// Needs macOS Quick Look and Chrome-free PDFKit.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn a_pdf_link_and_a_pdf_file_get_a_thumbnail_and_searchable_text() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let base = serve(vec![("/paper.pdf", "application/pdf", MINIMAL_PDF.as_bytes().to_vec()), ("/pdf/42", "application/pdf", MINIMAL_PDF.as_bytes().to_vec())]);
        let link = store.create_link(&format!("{base}/paper.pdf"), None, "", None).unwrap();
        let bare = store.create_link(&format!("{base}/pdf/42"), None, "", None).unwrap();
        let file_path = dir.path().join("local.pdf");
        std::fs::write(&file_path, MINIMAL_PDF).unwrap();
        let file = store.create_file(&file_path, None).unwrap();

        assert_eq!(drain(dir.path(), &services(&base)).unwrap(), 3);
        assert!(store.node(&bare.id).unwrap().unwrap().pdf);
        for id in [link.id.clone(), bare.id, file.id] {
            let node = store.node(&id).unwrap().unwrap();
            assert_eq!(node.content.as_deref(), Some("Hello brain"));
            assert!(matches!(node.kind, NodeKind::Link { shot: Shot::Ready { .. }, .. } | NodeKind::File { shot: Shot::Ready { .. }, .. }), "{:?}", node.kind);
        }
        assert_eq!(store.search("hello", 5).unwrap().len(), 3);
        assert!(dir.path().join("shots").join(format!("{}.pdf", link.id)).exists());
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
