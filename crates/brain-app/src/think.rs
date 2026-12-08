//! Asking Claude to think about a selection of notes. The app runs `claude -p`
//! with a JSON schema and writes the answer itself, so placement, edges and
//! undo stay the app's. Nothing here touches GPUI.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

pub const MAX_THOUGHTS: usize = 3;

const SCHEMA: &str = r#"{"type":"object","properties":{"notes":{"type":"array","minItems":1,"maxItems":3,"items":{"type":"object","properties":{"title":{"type":"string"},"body":{"type":"string"}},"required":["title","body"]}}},"required":["notes"]}"#;

/// A finder-launched app has a minimal PATH, so the usual install spots come first.
const CANDIDATES: &[&str] = &["/opt/homebrew/bin/claude", "/usr/local/bin/claude"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lens {
    Summary,
    Counterpoints,
    Questions,
    NextSteps,
}

impl Lens {
    pub const ALL: [Lens; 4] = [Lens::Summary, Lens::Counterpoints, Lens::Questions, Lens::NextSteps];

    /// The menu label and the instruction that steers the answer.
    const fn spec(self) -> (&'static str, &'static str) {
        match self {
            Lens::Summary => (
                "Summary",
                "Summarize what these notes say together: the core idea and how the pieces connect. \
                 Prefer one note; use more only for clearly distinct themes.",
            ),
            Lens::Counterpoints => (
                "Counterarguments",
                "Give the strongest counterarguments, objections and weak points of what these notes claim. \
                 Each note is one distinct objection with the reason behind it.",
            ),
            Lens::Questions => (
                "Open questions",
                "Raise the open questions these notes leave unanswered, and the gaps worth investigating. \
                 Each note is one question and why it matters.",
            ),
            Lens::NextSteps => (
                "Next steps",
                "Propose concrete next steps that follow from these notes. \
                 Each note is one step and the reason for it; a short `- [ ]` checklist is welcome.",
            ),
        }
    }

    pub const fn label(self) -> &'static str {
        self.spec().0
    }

    const fn instruction(self) -> &'static str {
        self.spec().1
    }

    /// The lens a menu digit picks.
    pub fn for_digit(key: &str) -> Option<Lens> {
        let n: usize = key.parse().ok()?;
        Self::ALL.get(n.checked_sub(1)?).copied()
    }
}

/// What the user asks about the selection: one of the suggested lenses or their own words.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    Lens(Lens),
    Free(String),
}

impl Question {
    fn instruction(&self) -> String {
        match self {
            Question::Lens(lens) => lens.instruction().to_owned(),
            Question::Free(text) => format!(
                "Answer the user's question about these notes: \"{text}\". \
                 Prefer one note; use more only when the answer naturally has distinct parts."
            ),
        }
    }

    /// The text an edge carries to say what was asked.
    pub fn label(&self) -> String {
        match self {
            Question::Lens(lens) => lens.label().to_owned(),
            Question::Free(text) => {
                let text = text.trim();
                if text.chars().count() <= LABEL_CHARS {
                    return text.to_owned();
                }
                let cut: String = text.chars().take(LABEL_CHARS).collect();
                format!("{}…", cut.trim_end())
            }
        }
    }
}

/// Context notes beyond this many are left out of the prompt.
pub const MAX_CONTEXT: usize = 6;
const CONTEXT_BODY_CHARS: usize = 600;
const LABEL_CHARS: usize = 60;

pub struct Source {
    pub title: String,
    pub body: String,
    /// The url of a link or image, the path of a file.
    pub link: Option<String>,
}

pub struct Ask {
    pub question: Question,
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

pub fn prompt(ask: &Ask) -> String {
    let mut text = format!(
        "These are notes from the user's canvas, a personal second brain.\n\
         Write in the same language as the notes.\n\
         Write atomic, short notes: a title of at most 8 words and a body of at most about 120 words. \
         Bodies are markdown; `- [ ]` checklists are allowed.\n\
         Do not restate the notes below.\n\n\
         Task: {}\n",
        ask.question.instruction()
    );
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
    let reply: Reply = serde_json::from_str(stdout).context("Claude did not reply with JSON")?;
    if reply.is_error {
        bail!("{}", reply.result.unwrap_or_else(|| "Claude failed".into()));
    }
    let output = reply.structured_output.context("Claude returned no notes")?;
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

fn binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BRAIN_CLAUDE") {
        return Some(p.into());
    }
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/claude"));
    home.into_iter()
        .chain(CANDIDATES.iter().map(PathBuf::from))
        .find(|p| p.exists())
        .or_else(|| on_path("claude"))
}

fn on_path(name: &str) -> Option<PathBuf> {
    let output = Command::new("which").arg(name).output().ok()?;
    let found = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| PathBuf::from(found.trim()))
}

pub fn claude(ask: &Ask) -> Result<Vec<Thought>> {
    if cfg!(test) {
        bail!("the real claude is never run in tests");
    }
    let binary = binary().context("Claude Code is not installed")?;
    run(&binary, ask)
}

fn run(binary: &Path, ask: &Ask) -> Result<Vec<Thought>> {
    let mut child = Command::new(binary)
        .args(["-p", "--tools", "", "--strict-mcp-config", "--no-session-persistence"])
        .args(["--output-format", "json", "--json-schema", SCHEMA])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => anyhow::anyhow!("Claude Code is not installed"),
            _ => anyhow::Error::new(e).context("could not start Claude"),
        })?;
    let mut stdin = child.stdin.take().context("Claude did not open its input")?;
    let prompt = prompt(ask);
    let writer = std::thread::spawn(move || stdin.write_all(prompt.as_bytes()));
    let output = child.wait_with_output().context("Claude did not finish")?;
    writer.join().ok();
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(line) = stderr.lines().find(|l| !l.trim().is_empty()) {
            bail!("Claude failed: {line}");
        }
        // A failed run can still say why on stdout.
        return Err(parse(&stdout).err().unwrap_or_else(|| anyhow::anyhow!("Claude failed")));
    }
    parse(&stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn ask() -> Ask {
        Ask {
            question: Question::Lens(Lens::Counterpoints),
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
    fn parse_rejects_garbage_and_replies_without_notes() {
        assert_eq!(parse("Segmentation fault").unwrap_err().to_string(), "Claude did not reply with JSON");
        assert_eq!(parse(r#"{"is_error":false,"result":"hi"}"#).unwrap_err().to_string(), "Claude returned no notes");
        assert_eq!(parse(r#"{"structured_output":{"notes":[]}}"#).unwrap_err().to_string(), "Claude returned no notes");
        assert!(parse(r#"{"structured_output":{"notes":[{"title":"x"}]}}"#).is_err());
    }

    #[test]
    fn prompt_carries_every_source_and_the_lens() {
        let text = prompt(&ask());
        for part in ["Remote work", "Teams ship faster apart.", "Study", "n=40", "https://example.com/study"] {
            assert!(text.contains(part), "missing {part:?} in {text}");
        }
        assert!(text.contains("counterarguments"));
        assert!(text.contains("same language"));
    }

    fn context_note(title: &str, body: &str) -> Source {
        Source { title: title.into(), body: body.into(), link: None }
    }

    #[test]
    fn prompt_for_a_free_question_quotes_it() {
        let mut free = ask();
        free.question = Question::Free("What is missing?".into());
        let text = prompt(&free);
        assert!(text.contains("\"What is missing?\""), "{text}");
        assert!(!text.contains("counterarguments"));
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
    fn edge_labels_name_the_lens_or_trim_a_long_question() {
        assert_eq!(Question::Lens(Lens::Questions).label(), "Open questions");
        assert_eq!(Question::Free("  What is missing?  ".into()).label(), "What is missing?");
        let long = "Why did the team choose this approach over every alternative that was on the table?";
        assert_eq!(Question::Free(long.into()).label(), "Why did the team choose this approach over every alternative…");
    }

    #[test]
    fn digits_pick_the_lenses_in_menu_order() {
        let picked: Vec<_> = ["0", "1", "2", "3", "4", "5", "x"].map(Lens::for_digit).into();
        assert_eq!(
            picked,
            [None, Some(Lens::Summary), Some(Lens::Counterpoints), Some(Lens::Questions), Some(Lens::NextSteps), None, None]
        );
        assert_eq!(Lens::NextSteps.label(), "Next steps");
    }

    fn script(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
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
    fn run_reports_the_first_line_of_stderr_when_claude_exits_badly() {
        let dir = tempfile::tempdir().unwrap();
        let fake = script(dir.path(), "cat >/dev/null; printf '\\nnot logged in\\nmore\\n' >&2; exit 1");
        assert_eq!(run(&fake, &ask()).unwrap_err().to_string(), "Claude failed: not logged in");
    }

    #[test]
    fn run_reports_a_missing_binary_as_not_installed() {
        let missing = Path::new("/nonexistent/claude");
        assert_eq!(run(missing, &ask()).unwrap_err().to_string(), "Claude Code is not installed");
    }
}
