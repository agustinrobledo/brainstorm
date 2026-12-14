//! How the app reaches Claude: the `claude` CLI that Ask Claude runs, and the
//! brain-mcp server that lets Claude Code and Claude Desktop read and write the
//! canvas. Probing shells out and reads files, so it runs off the main thread.
//! Nothing here touches GPUI.

use anyhow::{Context as _, Result, bail};
use brain_core::process::command;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The name the server is registered under, in both clients.
pub const SERVER: &str = "brainstorm";

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub cli: Cli,
    pub code: Link,
    pub desktop: Link,
    /// The file Claude Desktop reads its servers from, to edit by hand.
    pub desktop_config: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cli {
    Missing,
    Found { path: PathBuf, version: String, account: Account },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Account {
    SignedOut,
    /// The email of a Claude account, or how it signed in when there is none.
    SignedIn(String),
}

/// Whether a client runs this app's brain-mcp.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Connected,
    /// Registered under `SERVER`, but pointing at another binary, such as a
    /// build from source.
    Elsewhere(String),
    Disconnected,
    /// The client is not installed.
    Absent,
}

/// The brain-mcp that ships beside the app's binary, in the bundle or in target/.
pub fn bundled_server() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(format!("brain-mcp{}", std::env::consts::EXE_SUFFIX));
    path.exists().then_some(path)
}

pub fn probe(server: Option<&Path>) -> Status {
    let cli = crate::think::binary().map_or(Cli::Missing, |path| {
        let version = version(&path).unwrap_or_default();
        let account = account(&path);
        Cli::Found { path, version, account }
    });
    let code = match &cli {
        Cli::Missing => Link::Absent,
        Cli::Found { path, .. } => link(registered_in_code(path), server),
    };
    let desktop_config = desktop_config();
    let desktop = match &desktop_config {
        Some(config) if config.parent().is_some_and(Path::exists) => link(registered_in_desktop(config), server),
        _ => Link::Absent,
    };
    Status { cli, code, desktop, desktop_config }
}

/// What to run in a shell to register `server` with Claude Code: PowerShell
/// on Windows, which needs `&` to run a quoted path.
pub fn code_command(cli: &Path, server: &Path) -> String {
    let call = if cfg!(windows) { "& " } else { "" };
    format!("{call}\"{}\" mcp add {SERVER} -s user -- \"{}\"", cli.display(), server.display())
}

/// The `mcpServers` entry to put in Claude Desktop's config for `server`.
pub fn desktop_entry(server: &Path) -> String {
    let entry = serde_json::json!({ "mcpServers": { SERVER: { "command": server } } });
    serde_json::to_string_pretty(&entry).unwrap_or_default()
}

fn link(registered: Option<String>, server: Option<&Path>) -> Link {
    match registered {
        None => Link::Disconnected,
        Some(command) if server.is_some_and(|s| Path::new(&command) == s) => Link::Connected,
        Some(command) => Link::Elsewhere(command),
    }
}

fn version(cli: &Path) -> Option<String> {
    let output = command(cli).arg("--version").output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    // "2.1.336 (Claude Code)"
    text.split_whitespace().next().map(str::to_owned)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthStatus {
    logged_in: bool,
    email: Option<String>,
    auth_method: Option<String>,
}

fn account(cli: &Path) -> Account {
    let Ok(output) = command(cli).args(["auth", "status"]).output() else { return Account::SignedOut };
    parse_account(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_account(json: &str) -> Account {
    match serde_json::from_str::<AuthStatus>(json) {
        Ok(AuthStatus { logged_in: true, email: Some(email), .. }) => Account::SignedIn(email),
        Ok(AuthStatus { logged_in: true, auth_method, .. }) => {
            Account::SignedIn(auth_method.map_or("Signed in".into(), |m| format!("Signed in with {m}")))
        }
        _ => Account::SignedOut,
    }
}

/// The command Claude Code runs for `SERVER`, from `claude mcp get`.
fn registered_in_code(cli: &Path) -> Option<String> {
    let output = command(cli).args(["mcp", "get", SERVER]).current_dir(std::env::temp_dir()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_command(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_command(text: &str) -> Option<String> {
    text.lines().find_map(|line| line.trim().strip_prefix("Command:")).map(|c| c.trim().to_owned()).filter(|c| !c.is_empty())
}

pub fn connect_code(cli: &Path, server: &Path) -> Result<()> {
    // A server already registered under the name would make `add` fail.
    let _ = disconnect_code(cli);
    run(command(cli).args(["mcp", "add", SERVER, "-s", "user", "--"]).arg(server))
}

pub fn disconnect_code(cli: &Path) -> Result<()> {
    run(command(cli).args(["mcp", "remove", SERVER, "-s", "user"]))
}

fn run(command: &mut Command) -> Result<()> {
    let output = command.current_dir(std::env::temp_dir()).output().context("running claude")?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    bail!("{}", stderr.lines().next().unwrap_or("claude failed").trim())
}

/// Claude Desktop's folder, under `~/Library/Application Support` on macOS.
pub fn desktop_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        return Some(windows_desktop_dir(&local, Path::new(&std::env::var_os("APPDATA")?)));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/Claude"))
}

/// The Store (MSIX) install of Claude Desktop reads and writes a copy of
/// `%APPDATA%` inside its package, which other apps never see, so its folder
/// wins when the package is there. `%APPDATA%\Claude` can be left over from an
/// older install.
pub fn windows_desktop_dir(local_app_data: &Path, app_data: &Path) -> PathBuf {
    let package = std::fs::read_dir(local_app_data.join("Packages")).into_iter().flatten().flatten().find(|entry| {
        entry.file_name().to_str().and_then(|name| name.get(..7)).is_some_and(|prefix| prefix.eq_ignore_ascii_case("Claude_"))
    });
    match package {
        Some(package) => package.path().join("LocalCache").join("Roaming").join("Claude"),
        None => app_data.join("Claude"),
    }
}

/// Opens a terminal running `claude auth login`. On Windows the returned
/// child ends when signing in does; on macOS Terminal owns it and there is none.
pub fn sign_in(cli: &Path) -> Result<Option<std::process::Child>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let child = Command::new(cli).args(["auth", "login"]).creation_flags(CREATE_NEW_CONSOLE).spawn().context("opening a console")?;
        Ok(Some(child))
    }
    #[cfg(target_os = "macos")]
    {
        let shell = format!("'{}' auth login", cli.display().to_string().replace('\'', r"'\''"));
        let script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
            shell.replace('\\', r"\\").replace('"', "\\\"")
        );
        run(command("osascript").args(["-e", &script]))?;
        Ok(None)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        bail!("Run `{} auth login` in a terminal", cli.display())
    }
}

fn desktop_config() -> Option<PathBuf> {
    Some(desktop_dir()?.join("claude_desktop_config.json"))
}

fn registered_in_desktop(config: &Path) -> Option<String> {
    let text = std::fs::read_to_string(config).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    json.get("mcpServers")?.get(SERVER)?.get("command")?.as_str().map(str::to_owned)
}

pub fn connect_desktop(server: &Path) -> Result<()> {
    let config = desktop_config().context("no home folder")?;
    edit_desktop(&config, |servers| {
        servers.insert(SERVER.into(), serde_json::json!({ "command": server }));
    })
}

pub fn disconnect_desktop() -> Result<()> {
    let config = desktop_config().context("no home folder")?;
    edit_desktop(&config, |servers| {
        servers.remove(SERVER);
    })
}

/// Changes `mcpServers` in Claude Desktop's config and leaves every other key as it was.
pub fn edit_desktop(config: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> Result<()> {
    let mut json: Value = match std::fs::read_to_string(config) {
        Ok(text) if !text.trim().is_empty() => {
            serde_json::from_str(&text).with_context(|| format!("{} is not valid JSON", config.display()))?
        }
        Ok(_) => Value::Object(Map::new()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", config.display())),
    };
    let root = json.as_object_mut().context("Claude Desktop's config is not a JSON object")?;
    let servers = root.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    change(servers.as_object_mut().context("mcpServers is not a JSON object")?);
    let text = serde_json::to_string_pretty(&json)? + "\n";
    std::fs::write(config, text).with_context(|| format!("writing {}", config.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_reads_its_email_or_how_it_signed_in() {
        let email = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"a@b.co"}"#;
        assert_eq!(parse_account(email), Account::SignedIn("a@b.co".into()));
        let key = r#"{"loggedIn":true,"authMethod":"api key"}"#;
        assert_eq!(parse_account(key), Account::SignedIn("Signed in with api key".into()));
        assert_eq!(parse_account(r#"{"loggedIn":false}"#), Account::SignedOut);
        assert_eq!(parse_account("Not logged in"), Account::SignedOut);
    }

    #[test]
    fn the_command_comes_out_of_mcp_get() {
        let text = "brainstorm:\n  Scope: User config\n  Type: stdio\n  Command: /Applications/Brainstorm.app/Contents/MacOS/brain-mcp\n  Args:\n";
        assert_eq!(parse_command(text).as_deref(), Some("/Applications/Brainstorm.app/Contents/MacOS/brain-mcp"));
        assert_eq!(parse_command("No MCP server named \"brainstorm\"."), None);
    }

    #[test]
    fn a_registration_matches_only_this_apps_server() {
        let ours = Path::new("/Applications/Brainstorm.app/Contents/MacOS/brain-mcp");
        assert_eq!(link(Some(ours.display().to_string()), Some(ours)), Link::Connected);
        assert_eq!(link(Some("/src/target/release/brain-mcp".into()), Some(ours)), Link::Elsewhere("/src/target/release/brain-mcp".into()));
        assert_eq!(link(None, Some(ours)), Link::Disconnected);
    }

    #[test]
    fn desktop_edits_keep_the_other_servers_and_keys() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("claude_desktop_config.json");
        std::fs::write(&config, r#"{"mcpServers":{"other":{"command":"/x"}},"globalShortcut":"Alt+Space"}"#).unwrap();
        let order = |config: &Path| {
            let json: Value = serde_json::from_str(&std::fs::read_to_string(config).unwrap()).unwrap();
            json.as_object().unwrap().keys().cloned().collect::<Vec<_>>()
        };

        edit_desktop(&config, |s| {
            s.insert(SERVER.into(), serde_json::json!({ "command": "/b/brain-mcp" }));
        })
        .unwrap();
        assert_eq!(registered_in_desktop(&config).as_deref(), Some("/b/brain-mcp"));
        let json: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
        assert_eq!(json["mcpServers"]["other"]["command"], "/x");
        assert_eq!(json["globalShortcut"], "Alt+Space");
        assert_eq!(order(&config), ["mcpServers", "globalShortcut"], "keys keep their order");

        edit_desktop(&config, |s| {
            s.remove(SERVER);
        })
        .unwrap();
        assert_eq!(registered_in_desktop(&config), None);
        let json: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
        assert_eq!(json["mcpServers"]["other"]["command"], "/x");
    }

    #[test]
    fn the_commands_to_connect_by_hand_name_this_apps_server() {
        let server = Path::new("/Applications/Brainstorm.app/Contents/MacOS/brain-mcp");
        let call = if cfg!(windows) { "& " } else { "" };
        assert_eq!(
            code_command(Path::new("/bin/claude"), server),
            format!("{call}\"/bin/claude\" mcp add brainstorm -s user -- \"/Applications/Brainstorm.app/Contents/MacOS/brain-mcp\"")
        );
        let entry: Value = serde_json::from_str(&desktop_entry(server)).unwrap();
        assert_eq!(entry["mcpServers"]["brainstorm"]["command"], "/Applications/Brainstorm.app/Contents/MacOS/brain-mcp");
    }

    #[test]
    fn the_store_install_of_claude_desktop_wins_over_appdata() {
        let local = tempfile::tempdir().unwrap();
        let roaming = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(local.path().join("Packages/ClaudeHelper_abc")).unwrap();
        assert_eq!(windows_desktop_dir(local.path(), roaming.path()), roaming.path().join("Claude"));

        std::fs::create_dir_all(local.path().join("Packages/Claude_pzs8sxrjxfjjc")).unwrap();
        assert_eq!(
            windows_desktop_dir(local.path(), roaming.path()),
            local.path().join("Packages/Claude_pzs8sxrjxfjjc").join("LocalCache").join("Roaming").join("Claude")
        );
    }

    #[test]
    fn a_missing_desktop_config_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("claude_desktop_config.json");
        edit_desktop(&config, |s| {
            s.insert(SERVER.into(), serde_json::json!({ "command": "/b/brain-mcp" }));
        })
        .unwrap();
        assert_eq!(registered_in_desktop(&config).as_deref(), Some("/b/brain-mcp"));
    }
}
