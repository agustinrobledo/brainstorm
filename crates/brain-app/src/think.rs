//! Asking Claude to think about a selection of notes, or to sort loose notes
//! into topics. The app runs `claude -p` with a JSON schema and writes the
//! answer itself, so placement, edges and undo stay the app's. Nothing here
//! touches GPUI.

use anyhow::{Context, Result, bail};
use brain_core::process::command;
use serde::Deserialize;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

pub const MAX_THOUGHTS: usize = 3;

const SCHEMA: &str = r#"{"type":"object","properties":{"notes":{"type":"array","minItems":1,"maxItems":3,"items":{"type":"object","properties":{"title":{"type":"string"},"body":{"type":"string"}},"required":["title","body"]}}},"required":["notes"]}"#;

const TOPICS_SCHEMA: &str = r#"{"type":"object","properties":{"topics":{"type":"array","minItems":2,"maxItems":6,"items":{"type":"object","properties":{"title":{"type":"string"},"note_ids":{"type":"array","items":{"type":"string"}}},"required":["title","note_ids"]}}},"required":["topics"]}"#;

/// A finder-launched app has a minimal PATH, so the usual install spots come first.
const CANDIDATES: &[&str] = &["/opt/homebrew/bin/claude", "/usr/local/bin/claude"];

/// The text an edge carries to say what was asked: the question, cut on a word
/// boundary when it runs past `LABEL_CHARS`.
pub fn edge_label(question: &str) -> String {
    let text = question.trim();
    if text.chars().count() <= LABEL_CHARS {
        return text.to_owned();
    }
    let cut: Vec<char> = text.chars().take(LABEL_CHARS).collect();
    let boundary = (LABEL_CHARS - LABEL_WORD_REACH..LABEL_CHARS).rev().find(|&i| cut[i].is_whitespace());
    let kept: String = cut[..boundary.unwrap_or(LABEL_CHARS)].iter().collect();
    format!("{}…", kept.trim_end())
}

/// Context notes beyond this many are left out of the prompt.
pub const MAX_CONTEXT: usize = 6;
const CONTEXT_BODY_CHARS: usize = 600;
const LABEL_CHARS: usize = 32;
/// How far back from the cut a word boundary is worth taking.
const LABEL_WORD_REACH: usize = 10;

pub struct Source {
    pub title: String,
    pub body: String,
    /// The url of a link or image, the path of a file.
    pub link: Option<String>,
}

/// What is asked of the notes. An empty question in the field means `Summary`.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    Summary,
    Free(String),
}

impl Question {
    /// The text its edges carry.
    pub fn label(&self) -> String {
        match self {
            Question::Summary => "Summary".into(),
            Question::Free(text) => edge_label(text),
        }
    }
}

pub struct Ask {
    pub question: Question,
    /// Titles of the selected groups the sources sit inside; empty when notes were selected directly.
    pub groups: Vec<String>,
    pub sources: Vec<Source>,
    /// Notes linked to the sources, so asking about an answer continues its thread.
    pub context: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thought {
    pub title: String,
    pub body: String,
}

pub type Thinker = Arc<dyn Fn(&Ask) -> Result<Vec<Thought>> + Send + Sync>;

/// Loose notes to sort into topics. Claude names them `n1`, `n2`, … by position.
pub struct Organize {
    pub notes: Vec<Source>,
}

/// A topic Claude found: a short title and the notes under it, as indexes into
/// `Organize::notes`.
#[derive(Clone, Debug, PartialEq)]
pub struct Topic {
    pub title: String,
    pub notes: Vec<usize>,
}

pub type Organizer = Arc<dyn Fn(&Organize) -> Result<Vec<Topic>> + Send + Sync>;

/// Topics with fewer notes than this are not worth a group.
const MIN_TOPIC_NOTES: usize = 2;
const ORGANIZE_BODY_CHARS: usize = 300;

pub fn organize_prompt(request: &Organize) -> String {
    let mut text = String::from(
        "These are loose notes from the user's canvas, a personal second brain.\n\
         Write in the same language as the notes.\n\n\
         Task: Group the notes by topic. Return between 2 and 6 topics. \
         Each topic has a title of at most 4 words and the ids of its notes, such as n1. \
         Every note belongs to at most one topic. \
         Leave out a note that fits no topic.\n",
    );
    for (i, note) in request.notes.iter().enumerate() {
        text.push_str(&format!("\n--- n{}: {}\n", i + 1, note.title));
        text.push_str(&truncated(&note.body, ORGANIZE_BODY_CHARS));
        text.push('\n');
    }
    text
}

pub fn prompt(ask: &Ask) -> String {
    let mut text = String::from(
        "These are notes from the user's canvas, a personal second brain.\n\
         Write in the same language as the notes.\n",
    );
    match &ask.question {
        Question::Free(question) => text.push_str(&format!(
            "Write atomic, short notes: a title of at most 6 words and a body of at most about 60 words. \
             Bodies are markdown; `- [ ]` checklists are allowed, with at most 4 bullets or items per note. \
             If the answer needs more, split it into separate notes.\n\
             Do not restate the notes below.\n\n\
             Task: Answer the user's question about these notes: \"{question}\". \
             Prefer one note; use more only when the answer naturally has distinct parts.\n"
        )),
        Question::Summary => text.push_str(
            "Bodies are markdown.\n\
             Do not restate the notes below.\n\n\
             Task: Write exactly one note that synthesizes these notes. \
             Its title states the synthesis in at most 6 words. \
             Its body is at most about 80 words and names the main threads and how they relate.\n",
        ),
    }
    if !ask.groups.is_empty() {
        let titles: Vec<String> = ask.groups.iter().map(|t| format!("\"{t}\"")).collect();
        let noun = if titles.len() == 1 { "group" } else { "groups" };
        text.push_str(&format!("\nThese notes are inside the {noun} {}.\n", titles.join(", ")));
    }
    for (i, source) in ask.sources.iter().enumerate() {
        text.push_str(&format!("\n--- Note {}: {}\n", i + 1, source.title));
        if let Some(link) = &source.link {
            text.push_str(&format!("Link: {link}\n"));
        }
        text.push_str(&source.body);
        text.push('\n');
    }
    if !ask.context.is_empty() {
        text.push_str("\nContext: notes linked to the ones above, for background only.\n");
    }
    for note in ask.context.iter().take(MAX_CONTEXT) {
        text.push_str(&format!("\n--- Context: {}\n", note.title));
        text.push_str(&truncated(&note.body, CONTEXT_BODY_CHARS));
        text.push('\n');
    }
    text
}

fn truncated(body: &str, chars: usize) -> String {
    match body.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", body[..end].trim_end()),
        None => body.to_owned(),
    }
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    is_error: bool,
    result: Option<String>,
    structured_output: Option<serde_json::Value>,
}

/// The structured output of a reply, or the error text of a failed run.
fn structured(stdout: &str) -> Result<Option<serde_json::Value>> {
    let reply: Reply = serde_json::from_str(stdout).context("Claude did not reply with JSON")?;
    if reply.is_error {
        let text = reply.result.unwrap_or_else(|| "Claude failed".into());
        bail!("{}", setup_problem(&text).map_or(text, str::to_owned));
    }
    Ok(reply.structured_output)
}

#[derive(Deserialize)]
struct Output {
    notes: Vec<Note>,
}

#[derive(Deserialize)]
struct Note {
    title: String,
    body: String,
}

pub fn parse(stdout: &str) -> Result<Vec<Thought>> {
    let output = structured(stdout)?.context("Claude returned no notes")?;
    let output: Output = serde_json::from_value(output).context("Claude returned notes in an unexpected shape")?;
    let thoughts: Vec<Thought> = output
        .notes
        .into_iter()
        .take(MAX_THOUGHTS)
        .map(|n| Thought { title: n.title, body: n.body })
        .collect();
    if thoughts.is_empty() {
        bail!("Claude returned no notes");
    }
    Ok(thoughts)
}

#[derive(Deserialize)]
struct TopicsOutput {
    topics: Vec<RawTopic>,
}

#[derive(Deserialize)]
struct RawTopic {
    title: String,
    note_ids: Vec<String>,
}

/// The topics of a reply about `count` notes. Ids that name no note and notes
/// already in an earlier topic are dropped, then topics left with fewer than
/// two notes.
pub fn parse_topics(stdout: &str, count: usize) -> Result<Vec<Topic>> {
    let output = structured(stdout)?.context("Claude found no topics")?;
    let output: TopicsOutput = serde_json::from_value(output).context("Claude returned topics in an unexpected shape")?;
    let mut taken = vec![false; count];
    let mut topics = Vec::new();
    for raw in output.topics {
        // A note stays free for a later topic when this one is dropped.
        let mut claimed = taken.clone();
        let notes: Vec<usize> = raw
            .note_ids
            .iter()
            .filter_map(|id| id.trim().strip_prefix('n')?.parse::<usize>().ok()?.checked_sub(1))
            .filter(|&i| i < count && !std::mem::replace(&mut claimed[i], true))
            .collect();
        if notes.len() >= MIN_TOPIC_NOTES {
            taken = claimed;
            topics.push(Topic { title: raw.title.trim().to_owned(), notes });
        }
    }
    if topics.is_empty() {
        bail!("Claude found no topics");
    }
    Ok(topics)
}

pub fn binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BRAIN_CLAUDE") {
        return Some(p.into());
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|h| PathBuf::from(h).join(format!(".local/bin/claude{}", std::env::consts::EXE_SUFFIX)));
    home.into_iter()
        .chain(CANDIDATES.iter().map(PathBuf::from))
        .find(|p| p.exists())
        .or_else(|| on_path("claude"))
        .or_else(|| newest_bundled(&crate::claude_link::desktop_dir()?.join("claude-code")))
}

/// The newest Claude Code that Claude Desktop downloaded for itself, under
/// `<root>/<version>/`. The nesting below the version differs by platform:
/// `<hash>/claude.app/Contents/MacOS/claude` on macOS.
fn newest_bundled(root: &Path) -> Option<PathBuf> {
    let mut versions: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let key = name.to_str()?.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()?;
            Some((key, entry.path()))
        })
        .collect();
    versions.sort();
    let name = format!("claude{}", std::env::consts::EXE_SUFFIX);
    versions.iter().rev().find_map(|(_, dir)| find_file(dir, &name, 5))
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    entries.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| n == name)).cloned().or_else(|| {
        if depth == 0 {
            return None;
        }
        entries.iter().filter(|p| p.is_dir()).find_map(|p| find_file(p, name, depth - 1))
    })
}

fn on_path(name: &str) -> Option<PathBuf> {
    let output = command(if cfg!(windows) { "where" } else { "which" }).arg(name).output().ok()?;
    let found = String::from_utf8(output.stdout).ok()?;
    if !output.status.success() {
        return None;
    }
    if cfg!(windows) { startable(&found) } else { Some(PathBuf::from(found.trim())) }
}

/// The first path in `where`'s listing that Windows can start. An npm install
/// lists an extensionless shell script before its `claude.cmd`.
fn startable(listing: &str) -> Option<PathBuf> {
    listing
        .lines()
        .map(|line| PathBuf::from(line.trim()))
        .find(|path| path.extension().is_some_and(|ext| ["exe", "cmd", "bat"].iter().any(|e| ext.eq_ignore_ascii_case(e))))
}

pub fn claude(ask: &Ask) -> Result<Vec<Thought>> {
    run(&installed()?, ask)
}

pub fn organize(request: &Organize) -> Result<Vec<Topic>> {
    let count = request.notes.len();
    exec(&installed()?, TOPICS_SCHEMA, organize_prompt(request), |stdout| parse_topics(stdout, count))
}

fn installed() -> Result<PathBuf> {
    if cfg!(test) {
        bail!("the real claude is never run in tests");
    }
    binary().context(NOT_INSTALLED)
}

const NOT_INSTALLED: &str = "Claude Code isn't installed. Settings → Claude has the install guide.";
const SIGNED_OUT: &str = "Claude Code isn't signed in. Sign in from Settings → Claude, then ask again.";

/// What to do about a failure Claude Code explains only in its own terms,
/// such as "Please run /login".
fn setup_problem(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    ["/login", "not logged in", "invalid api key", "auth login"].iter().any(|s| lower.contains(s)).then_some(SIGNED_OUT)
}

fn run(binary: &Path, ask: &Ask) -> Result<Vec<Thought>> {
    exec(binary, SCHEMA, prompt(ask), parse)
}

/// Runs `claude -p` over `input` and hands its stdout to `parse`.
fn exec<T>(binary: &Path, schema: &str, input: String, parse: impl Fn(&str) -> Result<T>) -> Result<T> {
    let mut child = command(binary)
        .args(["-p", "--tools", "", "--strict-mcp-config", "--no-session-persistence"])
        .args(["--output-format", "json", "--json-schema", schema])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => anyhow::anyhow!(NOT_INSTALLED),
            _ => anyhow::Error::new(e).context("could not start Claude"),
        })?;
    let mut stdin = child.stdin.take().context("Claude did not open its input")?;
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().context("Claude did not finish")?;
    writer.join().ok();
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(line) = stderr.lines().find(|l| !l.trim().is_empty()) {
            bail!("{}", setup_problem(line).map_or_else(|| format!("Claude failed: {}", line.trim()), str::to_owned));
        }
        // A failed run can still say why on stdout.
        return Err(parse(&stdout).err().unwrap_or_else(|| anyhow::anyhow!("Claude failed")));
    }
    parse(&stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_desktops_newest_download_is_found() {
        let root = tempfile::tempdir().unwrap();
        let name = format!("claude{}", std::env::consts::EXE_SUFFIX);
        for version in ["2.1.9", "2.1.10"] {
            let dir = root.path().join(version).join("e2e7c90ab5e3").join("claude.app/Contents/MacOS");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(&name), "").unwrap();
        }
        std::fs::create_dir_all(root.path().join("2.1.11").join("partial")).unwrap();
        let expected = root.path().join("2.1.10/e2e7c90ab5e3/claude.app/Contents/MacOS").join(&name);
        assert_eq!(newest_bundled(root.path()), Some(expected));
    }

    fn ask() -> Ask {
        Ask {
            question: Question::Free("What are the weak points?".into()),
            groups: Vec::new(),
            context: Vec::new(),
            sources: vec![
                Source { title: "Remote work".into(), body: "Teams ship faster apart.".into(), link: None },
                Source { title: "Study".into(), body: "n=40".into(), link: Some("https://example.com/study".into()) },
            ],
        }
    }

    #[test]
    fn parse_reads_the_notes_out_of_a_real_reply() {
        let stdout = r#"{"type":"result","subtype":"success","is_error":false,"duration_ms":14000,
            "result":"","session_id":"abc","total_cost_usd":0.02,
            "structured_output":{"notes":[{"title":"Selection bias","body":"Who answered?"},{"title":"Small sample","body":"- [ ] Find more data"}]}}"#;
        assert_eq!(
            parse(stdout).unwrap(),
            vec![
                Thought { title: "Selection bias".into(), body: "Who answered?".into() },
                Thought { title: "Small sample".into(), body: "- [ ] Find more data".into() },
            ]
        );
    }

    #[test]
    fn parse_surfaces_the_error_text_of_a_failed_run() {
        let stdout = r#"{"is_error":true,"result":"Credit balance is too low","structured_output":null}"#;
        assert_eq!(parse(stdout).unwrap_err().to_string(), "Credit balance is too low");
    }

    #[test]
    fn a_signed_out_run_says_where_to_sign_in() {
        let stdout = r#"{"is_error":true,"result":"Not logged in · Please run /login","structured_output":null}"#;
        assert_eq!(parse(stdout).unwrap_err().to_string(), SIGNED_OUT);
        assert_eq!(setup_problem("Invalid API key · Please run /login"), Some(SIGNED_OUT));
        assert_eq!(setup_problem("Credit balance is too low"), None);
    }

    #[test]
    fn parse_rejects_garbage_and_replies_without_notes() {
        assert_eq!(parse("Segmentation fault").unwrap_err().to_string(), "Claude did not reply with JSON");
        assert_eq!(parse(r#"{"is_error":false,"result":"hi"}"#).unwrap_err().to_string(), "Claude returned no notes");
        assert_eq!(parse(r#"{"structured_output":{"notes":[]}}"#).unwrap_err().to_string(), "Claude returned no notes");
        assert!(parse(r#"{"structured_output":{"notes":[{"title":"x"}]}}"#).is_err());
    }

    #[test]
    fn prompt_carries_every_source_and_quotes_the_question() {
        let text = prompt(&ask());
        for part in ["Remote work", "Teams ship faster apart.", "Study", "n=40", "https://example.com/study"] {
            assert!(text.contains(part), "missing {part:?} in {text}");
        }
        assert!(text.contains("\"What are the weak points?\""), "{text}");
        assert!(text.contains("same language"));
        for limit in ["at most 6 words", "about 60 words", "at most 4 bullets or items", "split it into separate notes"] {
            assert!(text.contains(limit), "missing {limit:?} in {text}");
        }
    }

    #[test]
    fn a_summary_prompt_asks_for_one_note_and_names_the_group() {
        let mut ask = ask();
        ask.question = Question::Summary;
        ask.groups = vec!["Research".into()];
        let text = prompt(&ask);
        for part in ["exactly one note", "at most 6 words", "about 80 words", "same language", "These notes are inside the group \"Research\"."] {
            assert!(text.contains(part), "missing {part:?} in {text}");
        }
        assert!(text.find("inside the group").unwrap() < text.find("--- Note 1").unwrap());
        assert!(!prompt(&self::ask()).contains("inside the group"));
        assert_eq!(Question::Summary.label(), "Summary");
        assert_eq!(Question::Free("  Why?  ".into()).label(), "Why?");
    }

    fn context_note(title: &str, body: &str) -> Source {
        Source { title: title.into(), body: body.into(), link: None }
    }

    #[test]
    fn prompt_lists_context_notes_under_their_own_section() {
        let mut with = ask();
        with.context = vec![context_note("Earlier answer", "It depends on team size.")];
        let text = prompt(&with);
        let (notes, context) = text.split_once("Context:").expect("a Context section");
        assert!(notes.contains("Remote work") && !notes.contains("Earlier answer"));
        assert!(context.contains("Earlier answer") && context.contains("It depends on team size."));
        assert!(!prompt(&ask()).contains("Context"));
    }

    #[test]
    fn prompt_keeps_six_context_notes_and_cuts_long_bodies() {
        let mut with = ask();
        with.context = (1..=8).map(|i| context_note(&format!("Neighbor {i}"), &"x".repeat(700))).collect();
        let text = prompt(&with);
        assert!(text.contains("Neighbor 6") && !text.contains("Neighbor 7"));
        assert!(text.contains(&format!("{}…", "x".repeat(600))));
        assert!(!text.contains(&"x".repeat(601)));
    }

    #[test]
    fn edge_labels_keep_a_short_question_and_cut_a_long_one_on_a_word() {
        assert_eq!(edge_label("  What is missing?  "), "What is missing?");
        let long = "Why did the team choose this approach over every alternative that was on the table?";
        assert_eq!(edge_label(long), "Why did the team choose this…");
        let unbroken = "a".repeat(40);
        assert_eq!(edge_label(&unbroken), format!("{}…", "a".repeat(32)));
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    #[cfg(unix)]
    fn run_sends_the_prompt_on_stdin_and_reads_the_notes_from_stdout() {
        let dir = tempfile::tempdir().unwrap();
        let fake = script(
            dir.path(),
            r#"grep -q "Remote work" || exit 3
echo '{"is_error":false,"structured_output":{"notes":[{"title":"T","body":"B"}]}}'"#,
        );
        assert_eq!(run(&fake, &ask()).unwrap(), vec![Thought { title: "T".into(), body: "B".into() }]);
    }

    #[test]
    #[cfg(unix)]
    fn run_reports_the_first_line_of_stderr_when_claude_exits_badly() {
        let dir = tempfile::tempdir().unwrap();
        let fake = script(dir.path(), "cat >/dev/null; printf '\\nrate limited\\nmore\\n' >&2; exit 1");
        assert_eq!(run(&fake, &ask()).unwrap_err().to_string(), "Claude failed: rate limited");
        let signed_out = script(dir.path(), "cat >/dev/null; echo 'Not logged in · Please run /login' >&2; exit 1");
        assert_eq!(run(&signed_out, &ask()).unwrap_err().to_string(), SIGNED_OUT);
    }

    #[test]
    fn where_listings_give_the_first_path_windows_can_start() {
        let npm = "C:\\Users\\me\\AppData\\Roaming\\npm\\claude\r\nC:\\Users\\me\\AppData\\Roaming\\npm\\claude.cmd\r\n";
        assert_eq!(startable(npm), Some(PathBuf::from(r"C:\Users\me\AppData\Roaming\npm\claude.cmd")));
        assert_eq!(startable("C:\\Users\\me\\.local\\bin\\claude.EXE\r\n"), Some(PathBuf::from(r"C:\Users\me\.local\bin\claude.EXE")));
        assert_eq!(startable("C:\\npm\\claude\r\n"), None);
    }

    #[test]
    fn run_reports_a_missing_binary_as_not_installed() {
        let missing = Path::new("/nonexistent/claude");
        assert_eq!(run(missing, &ask()).unwrap_err().to_string(), NOT_INSTALLED);
    }

    fn organize_request() -> Organize {
        let note = |title: &str, body: &str| Source { title: title.into(), body: body.into(), link: None };
        Organize { notes: vec![note("Pricing", "Charge per seat."), note("Hiring", &"x".repeat(400)), note("Churn", "")] }
    }

    #[test]
    fn the_organize_prompt_lists_notes_by_short_id_with_title_and_a_cut_body() {
        let text = organize_prompt(&organize_request());
        for part in ["--- n1: Pricing", "Charge per seat.", "--- n2: Hiring", "--- n3: Churn", "same language", "at most 4 words", "between 2 and 6 topics", "at most one topic", "Leave out a note"] {
            assert!(text.contains(part), "missing {part:?} in {text}");
        }
        assert!(text.contains(&format!("{}…", "x".repeat(300))));
        assert!(!text.contains(&"x".repeat(301)));
    }

    fn topics_reply(topics: &str) -> String {
        format!(r#"{{"is_error":false,"structured_output":{{"topics":{topics}}}}}"#)
    }

    #[test]
    fn parse_topics_maps_short_ids_back_to_indexes() {
        let stdout = topics_reply(r#"[{"title":" Money ","note_ids":["n1","n3"]},{"title":"People","note_ids":["n2","n4"]}]"#);
        assert_eq!(
            parse_topics(&stdout, 4).unwrap(),
            vec![Topic { title: "Money".into(), notes: vec![0, 2] }, Topic { title: "People".into(), notes: vec![1, 3] }]
        );
    }

    #[test]
    fn parse_topics_drops_unknown_ids_repeats_and_topics_under_two_notes() {
        let stdout = topics_reply(
            r#"[{"title":"A","note_ids":["n1","n9","n0","x2","n2","n2"]},
                {"title":"B","note_ids":["n1","n3"]},
                {"title":"C","note_ids":["n3","n4"]}]"#,
        );
        assert_eq!(
            parse_topics(&stdout, 4).unwrap(),
            vec![Topic { title: "A".into(), notes: vec![0, 1] }, Topic { title: "C".into(), notes: vec![2, 3] }]
        );
    }

    #[test]
    fn parse_topics_fails_when_nothing_valid_is_left() {
        let lone = topics_reply(r#"[{"title":"A","note_ids":["n1"]},{"title":"B","note_ids":["n7","n8"]}]"#);
        assert_eq!(parse_topics(&lone, 3).unwrap_err().to_string(), "Claude found no topics");
        assert_eq!(parse_topics(&topics_reply("[]"), 3).unwrap_err().to_string(), "Claude found no topics");
        assert_eq!(parse_topics(r#"{"is_error":false}"#, 3).unwrap_err().to_string(), "Claude found no topics");
        assert_eq!(parse_topics("oops", 3).unwrap_err().to_string(), "Claude did not reply with JSON");
        let failed = r#"{"is_error":true,"result":"Credit balance is too low"}"#;
        assert_eq!(parse_topics(failed, 3).unwrap_err().to_string(), "Credit balance is too low");
    }

    #[test]
    #[cfg(unix)]
    fn exec_sends_the_organize_prompt_and_reads_the_topics() {
        let dir = tempfile::tempdir().unwrap();
        let fake = script(
            dir.path(),
            r#"grep -q "n1: Pricing" || exit 3
echo '{"is_error":false,"structured_output":{"topics":[{"title":"T","note_ids":["n1","n2"]}]}}'"#,
        );
        let topics = exec(&fake, TOPICS_SCHEMA, organize_prompt(&organize_request()), |out| parse_topics(out, 3)).unwrap();
        assert_eq!(topics, vec![Topic { title: "T".into(), notes: vec![0, 1] }]);
    }
}
