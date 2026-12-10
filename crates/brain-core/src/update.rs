//! New versions come from the repo's public GitHub Releases: a dmg on macOS,
//! a zip of the install folder on Windows. A file ureq downloads carries no
//! quarantine flag, so the ad-hoc signed app inside the dmg runs without
//! Gatekeeper asking.

use crate::process::command;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const REPO: &str = "agustinrobledo/brainstorm";
const USER_AGENT: &str = "Brainstorm-updater";

/// A published version and the asset that installs it on this platform.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// Without the tag's leading `v`.
    pub version: String,
    pub asset: String,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// The release in a GitHub API `releases/latest` response, with the asset for
/// `os` as `std::env::consts::OS` names it.
pub fn parse_release(json: &str, os: &str) -> Result<Release> {
    let release: GithubRelease = serde_json::from_str(json).context("reading the release from GitHub")?;
    let (suffix, what) = match os {
        "windows" => ("-windows-x64.zip", "Windows zip"),
        _ => (".dmg", "dmg"),
    };
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name.ends_with(suffix))
        .with_context(|| format!("release {} has no {what}", release.tag_name))?;
    let version = release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name).to_owned();
    Ok(Release { version, asset: asset.browser_download_url })
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).build().new_agent()
}

/// The newest published release, or `None` while there is none: GitHub
/// answers 404 for a repo with no releases.
pub fn latest() -> Result<Option<Release>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = agent(10)
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call();
    let json = match response {
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        other => other.and_then(|mut r| r.body_mut().read_to_string()).context("checking GitHub for a new version")?,
    };
    parse_release(&json, std::env::consts::OS).map(Some)
}

fn version_parts(v: &str) -> Option<Vec<u64>> {
    let v = v.trim();
    v.strip_prefix('v').unwrap_or(v).split('.').map(|p| p.parse().ok()).collect()
}

/// Whether `candidate` is a later version than `current`, compared number by number.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let (Some(mut current), Some(mut candidate)) = (version_parts(current), version_parts(candidate)) else {
        return false;
    };
    let len = current.len().max(candidate.len());
    current.resize(len, 0);
    candidate.resize(len, 0);
    candidate > current
}

/// The `.app` bundle `exe` runs from, or `None` for a bare binary like `target/debug/brain-app`.
#[cfg(not(windows))]
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".app")))
        .map(Path::to_path_buf)
}

/// The folder `exe` was installed into, which holds brain-mcp and the fonts
/// beside it. A build in `target\debug` has neither.
#[cfg(windows)]
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let installed = dir.join("brain-mcp.exe").is_file() && dir.join("fonts").is_dir();
    installed.then(|| dir.to_path_buf())
}

/// A hidden path beside `bundle`. Being on the same volume keeps renames atomic.
fn sibling(bundle: &Path, suffix: &str) -> PathBuf {
    let name = bundle.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    bundle.with_file_name(format!(".{name}.{suffix}"))
}

fn remove_if_present(path: &Path) -> Result<()> {
    let removed = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let output = cmd.output().with_context(|| format!("running {:?}", cmd.get_program()))?;
    if !output.status.success() {
        bail!("{:?} failed: {}", cmd.get_program(), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// Downloads `release`'s asset and puts the app inside it where `bundle` is.
pub fn install(release: &Release, bundle: &Path) -> Result<()> {
    let work = std::env::temp_dir().join(format!("brainstorm-update-{}", std::process::id()));
    remove_if_present(&work)?;
    std::fs::create_dir_all(&work).with_context(|| format!("creating {}", work.display()))?;
    let result = install_from(release, bundle, &work);
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn download(release: &Release, to: &Path) -> Result<()> {
    let mut response = agent(600)
        .get(&release.asset)
        .header("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("downloading version {}", release.version))?;
    let mut file = std::fs::File::create(to)?;
    std::io::copy(&mut response.body_mut().as_reader(), &mut file)
        .with_context(|| format!("downloading version {}", release.version))?;
    Ok(())
}

#[cfg(not(windows))]
fn install_from(release: &Release, bundle: &Path, work: &Path) -> Result<()> {
    let dmg = work.join("Brainstorm.dmg");
    download(release, &dmg)?;

    let mount = work.join("mnt");
    std::fs::create_dir(&mount)?;
    run(command("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg))
    .context("opening the downloaded dmg")?;
    let incoming = sibling(bundle, "incoming");
    let copied = copy_app(&mount, &incoming);
    let _ = run(command("/usr/bin/hdiutil").arg("detach").arg(&mount).arg("-force"));
    copied?;
    replace_bundle(&incoming, bundle)
}

#[cfg(windows)]
fn install_from(release: &Release, dir: &Path, work: &Path) -> Result<()> {
    let zip = work.join("Brainstorm.zip");
    download(release, &zip)?;

    // Unpacked inside `dir`, so moving each entry into place is a rename on one volume.
    let incoming = dir.join(".incoming");
    remove_if_present(&incoming)?;
    std::fs::create_dir(&incoming).with_context(|| format!("creating {}", incoming.display()))?;
    let unpacked = run(command(system32("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&incoming))
        .context("unpacking the downloaded zip")
        .and_then(|()| replace_entries(&incoming, dir));
    let _ = remove_if_present(&incoming);
    unpacked
}

#[cfg(windows)]
fn system32(program: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join("System32").join(program)
}

#[cfg(not(windows))]
fn copy_app(mount: &Path, incoming: &Path) -> Result<()> {
    let app = std::fs::read_dir(mount)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "app") && !p.is_symlink())
        .context("the dmg holds no app")?;
    remove_if_present(incoming)?;
    let parent = incoming.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir(incoming).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => anyhow::anyhow!("no permission to write {}", parent.display()),
        _ => anyhow::Error::new(e).context(format!("creating {}", incoming.display())),
    })?;
    if let Err(e) = run(command("/usr/bin/ditto").arg(&app).arg(incoming)) {
        let _ = std::fs::remove_dir_all(incoming);
        return Err(e.context(format!("copying the new version into {}", parent.display())));
    }
    Ok(())
}

/// Swaps `incoming` in for `bundle`. A run that crashed partway leaves the old
/// app beside it, hidden, and the next run removes it or, if `bundle` is gone,
/// replaces it.
pub fn replace_bundle(incoming: &Path, bundle: &Path) -> Result<()> {
    let aside = sibling(bundle, "old");
    if bundle.exists() {
        remove_if_present(&aside)?;
        std::fs::rename(bundle, &aside).with_context(|| format!("moving {} aside", bundle.display()))?;
    }
    if let Err(e) = std::fs::rename(incoming, bundle) {
        if aside.exists() {
            let _ = std::fs::rename(&aside, bundle);
        }
        return Err(e).with_context(|| format!("putting the new version at {}", bundle.display()));
    }
    remove_if_present(&aside)
}

fn old(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".old");
    path.with_file_name(name)
}

/// Moves each entry of `incoming` into `dir`, the one it replaces renamed to
/// `<name>.old` first: Windows lets a running exe be renamed, not replaced.
/// A failure puts back every entry moved so far. The app removes the `.old`
/// ones at its next start, with `remove_old`.
pub fn replace_entries(incoming: &Path, dir: &Path) -> Result<()> {
    let mut moved: Vec<(PathBuf, bool)> = Vec::new();
    for entry in std::fs::read_dir(incoming).with_context(|| format!("reading {}", incoming.display()))? {
        let result = entry.map_err(anyhow::Error::from).and_then(|entry| {
            let live = dir.join(entry.file_name());
            let aside = old(&live);
            let existed = live.symlink_metadata().is_ok();
            if existed {
                remove_if_present(&aside)?;
                std::fs::rename(&live, &aside).with_context(|| format!("moving {} aside", live.display()))?;
            }
            if let Err(e) = std::fs::rename(entry.path(), &live) {
                if existed {
                    let _ = std::fs::rename(&aside, &live);
                }
                return Err(e).with_context(|| format!("putting the new version at {}", live.display()));
            }
            Ok((live, existed))
        });
        match result {
            Ok(done) => moved.push(done),
            Err(e) => {
                for (live, existed) in moved.into_iter().rev() {
                    if remove_if_present(&live).is_ok() && existed {
                        let _ = std::fs::rename(old(&live), &live);
                    }
                }
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Removes what `replace_entries` set aside in `dir`. One that is still
/// running, like a brain-mcp a client has open, stays until a later start.
pub fn remove_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().ends_with(".old") {
            let _ = remove_if_present(&entry.path());
        }
    }
}

/// Opens `bundle` once this process has exited. The caller quits right after.
#[cfg(not(windows))]
pub fn relaunch(bundle: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let script = format!("while kill -0 {} 2>/dev/null; do sleep 0.2; done; /usr/bin/open \"$0\"", std::process::id());
    command("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("relaunching Brainstorm")?;
    Ok(())
}

/// Starts `dir`'s Brainstorm.exe once this process has exited. The caller quits right after.
#[cfg(windows)]
pub fn relaunch(dir: &Path) -> Result<()> {
    let exe = dir.join("Brainstorm.exe");
    let script = format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; Start-Process -FilePath {}",
        std::process::id(),
        powershell_quoted(&exe.to_string_lossy())
    );
    command(system32(r"WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("relaunching Brainstorm")?;
    Ok(())
}

/// `text` as a PowerShell single-quoted string, which expands nothing.
/// PowerShell also reads the typographic single quotes as quotes.
#[cfg(any(windows, test))]
fn powershell_quoted(text: &str) -> String {
    let mut quoted = String::from("'");
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &str = r#"{
      "url": "https://api.github.com/repos/agustinrobledo/brainstorm/releases/1",
      "html_url": "https://github.com/agustinrobledo/brainstorm/releases/tag/v0.2.0",
      "id": 1,
      "tag_name": "v0.2.0",
      "name": "v0.2.0",
      "draft": false,
      "prerelease": false,
      "published_at": "2026-12-09T12:00:00Z",
      "assets": [
        {
          "name": "notes.txt",
          "content_type": "text/plain",
          "size": 12,
          "browser_download_url": "https://github.com/agustinrobledo/brainstorm/releases/download/v0.2.0/notes.txt"
        },
        {
          "name": "Brainstorm-0.2.0.dmg",
          "content_type": "application/x-apple-diskimage",
          "size": 9437184,
          "browser_download_url": "https://github.com/agustinrobledo/brainstorm/releases/download/v0.2.0/Brainstorm-0.2.0.dmg"
        }
      ],
      "body": "**Full Changelog**: v0.1.0...v0.2.0"
    }"#;

    #[test]
    fn a_release_is_its_tag_without_the_v_and_its_dmg() {
        assert_eq!(
            parse_release(LATEST, "macos").unwrap(),
            Release {
                version: "0.2.0".into(),
                asset: "https://github.com/agustinrobledo/brainstorm/releases/download/v0.2.0/Brainstorm-0.2.0.dmg".into(),
            }
        );
        let err = parse_release(r#"{"tag_name": "v0.3.0", "assets": []}"#, "macos").unwrap_err();
        assert_eq!(err.to_string(), "release v0.3.0 has no dmg");
    }

    #[test]
    fn windows_takes_the_zip_and_not_the_installer() {
        let asset = |name: &str| format!(r#"{{"name": "{name}", "browser_download_url": "https://x/{name}"}}"#);
        let json = format!(
            r#"{{"tag_name": "v0.2.0", "assets": [{}, {}, {}]}}"#,
            asset("Brainstorm-0.2.0.dmg"),
            asset("Brainstorm-0.2.0-windows-x64-setup.exe"),
            asset("Brainstorm-0.2.0-windows-x64.zip"),
        );
        assert_eq!(
            parse_release(&json, "windows").unwrap(),
            Release { version: "0.2.0".into(), asset: "https://x/Brainstorm-0.2.0-windows-x64.zip".into() }
        );
        let err = parse_release(LATEST, "windows").unwrap_err();
        assert_eq!(err.to_string(), "release v0.2.0 has no Windows zip");
    }

    #[test]
    fn versions_compare_number_by_number() {
        assert!(is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("0.9.0", "0.10.0"));
        assert!(!is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("v0.1.0", "v0.1.1"));
        assert!(is_newer("0.1.0", "v1.0"));
        assert!(!is_newer("0.2.0", "v0.2.0"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("0.1.0", "latest"));
        assert!(!is_newer("0.1.0", "1.0.0-beta"));
        assert!(!is_newer("0.1.0", ""));
    }

    #[test]
    #[cfg(not(windows))]
    fn the_bundle_is_the_nearest_app_above_the_binary() {
        let exe = Path::new("/Applications/Brainstorm.app/Contents/MacOS/Brainstorm");
        assert_eq!(bundle_of(exe), Some(PathBuf::from("/Applications/Brainstorm.app")));
        let nested = Path::new("/Users/me/Outer.app/Contents/Inner.app/Contents/MacOS/Inner");
        assert_eq!(bundle_of(nested), Some(PathBuf::from("/Users/me/Outer.app/Contents/Inner.app")));
        assert_eq!(bundle_of(Path::new("/Users/me/brainstorm/target/debug/brain-app")), None);
    }

    #[test]
    #[cfg(windows)]
    fn an_installed_exe_sits_beside_brain_mcp_and_the_fonts() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Brainstorm.exe");
        assert_eq!(bundle_of(&exe), None);
        std::fs::write(dir.path().join("brain-mcp.exe"), "").unwrap();
        assert_eq!(bundle_of(&exe), None);
        std::fs::create_dir(dir.path().join("fonts")).unwrap();
        assert_eq!(bundle_of(&exe), Some(dir.path().to_path_buf()));
    }

    fn app(path: &Path, version: &str) {
        std::fs::create_dir_all(path.join("Contents")).unwrap();
        std::fs::write(path.join("Contents/version"), version).unwrap();
    }

    fn version_at(path: &Path) -> String {
        std::fs::read_to_string(path.join("Contents/version")).unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn the_new_bundle_takes_the_old_ones_place_and_nothing_is_left_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let (bundle, incoming) = (dir.path().join("Brainstorm.app"), dir.path().join(".Brainstorm.app.incoming"));
        app(&bundle, "0.1.0");
        app(&incoming, "0.2.0");

        replace_bundle(&incoming, &bundle).unwrap();

        assert_eq!(version_at(&bundle), "0.2.0");
        assert_eq!(names(dir.path()), ["Brainstorm.app"]);
    }

    #[test]
    fn a_run_that_crashed_partway_is_finished_by_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Brainstorm.app");
        let (aside, incoming) = (dir.path().join(".Brainstorm.app.old"), dir.path().join(".Brainstorm.app.incoming"));

        // Crashed after a full swap, before removing the old app.
        app(&bundle, "0.2.0");
        app(&aside, "0.1.0");
        app(&incoming, "0.3.0");
        replace_bundle(&incoming, &bundle).unwrap();
        assert_eq!(version_at(&bundle), "0.3.0");
        assert_eq!(names(dir.path()), ["Brainstorm.app"]);

        // Crashed between the two renames: only the hidden old app is left.
        std::fs::rename(&bundle, &aside).unwrap();
        app(&incoming, "0.4.0");
        replace_bundle(&incoming, &bundle).unwrap();
        assert_eq!(version_at(&bundle), "0.4.0");
        assert_eq!(names(dir.path()), ["Brainstorm.app"]);
    }

    #[test]
    fn a_failed_swap_puts_the_old_bundle_back() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Brainstorm.app");
        app(&bundle, "0.1.0");

        let err = replace_bundle(&dir.path().join("missing.app"), &bundle).unwrap_err();

        assert_eq!(err.to_string(), format!("putting the new version at {}", bundle.display()));
        assert_eq!(version_at(&bundle), "0.1.0");
        assert_eq!(names(dir.path()), ["Brainstorm.app"]);
    }

    fn install_folder(dir: &Path, version: &str) {
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        std::fs::write(dir.join("Brainstorm.exe"), version).unwrap();
        std::fs::write(dir.join("brain-mcp.exe"), version).unwrap();
        std::fs::write(dir.join("fonts/Inter.otf"), version).unwrap();
    }

    fn file(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn each_new_entry_takes_its_place_and_the_old_ones_wait_aside_until_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let (live, incoming) = (dir.path().join("live"), dir.path().join("incoming"));
        install_folder(&live, "0.1.0");
        std::fs::write(live.join("Brainstorm.exe.old"), "0.0.9").unwrap();
        install_folder(&incoming, "0.2.0");

        replace_entries(&incoming, &live).unwrap();

        assert_eq!(file(&live.join("Brainstorm.exe")), "0.2.0");
        assert_eq!(file(&live.join("fonts/Inter.otf")), "0.2.0");
        assert_eq!(file(&live.join("Brainstorm.exe.old")), "0.1.0");
        assert_eq!(names(&incoming), Vec::<String>::new());

        remove_old(&live);
        assert_eq!(names(&live), ["Brainstorm.exe", "brain-mcp.exe", "fonts"]);
    }

    #[test]
    #[cfg(unix)]
    fn a_failed_entry_puts_back_the_ones_already_moved() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |dir: &Path, mode| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (live, incoming) = (dir.path().join("live"), dir.path().join("incoming"));
        install_folder(&live, "0.1.0");
        install_folder(&incoming, "0.2.0");
        std::fs::write(incoming.join("readme.txt"), "new").unwrap();
        // A stale fonts.old that cannot be removed stops the swap partway.
        std::fs::create_dir_all(live.join("fonts.old/busy")).unwrap();
        std::fs::write(live.join("fonts.old/busy/file"), "").unwrap();
        mode(&live.join("fonts.old/busy"), 0o500);

        let result = replace_entries(&incoming, &live);
        mode(&live.join("fonts.old/busy"), 0o700);

        assert!(result.is_err());
        assert_eq!(file(&live.join("Brainstorm.exe")), "0.1.0");
        assert_eq!(file(&live.join("brain-mcp.exe")), "0.1.0");
        assert_eq!(file(&live.join("fonts/Inter.otf")), "0.1.0");
        assert!(!live.join("readme.txt").exists());
        assert!(!live.join("Brainstorm.exe.old").exists());
    }

    #[test]
    fn powershell_strings_double_every_kind_of_single_quote() {
        assert_eq!(powershell_quoted(r"C:\Users\O'Neil\Brainstorm.exe"), r"'C:\Users\O''Neil\Brainstorm.exe'");
        assert_eq!(powershell_quoted("a\u{2019}b $x"), "'a\u{2019}\u{2019}b $x'");
    }
}
