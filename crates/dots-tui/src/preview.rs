//! External previewers (design D6, `ui.toml` `[previewer]`): a command gets a body on stdin
//! (`{width}` in it is replaced by the column's width) and its ANSI output is shown instead of
//! the built-in rendering. Each one runs on its own thread; results are cached by body key
//! (an id and its revision) and width. A missing or failing command falls back to the built-in
//! renderer, and the status bar says so once per command.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::model::{Body, BodyKind, Line};
use crate::options::Previewers;

#[derive(Debug, Clone)]
enum Slot {
    Running,
    Ready(Vec<Line>),
    Failed,
}

/// Why a previewer gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    NotFound,
    Failed(String),
}

type Key = (BodyKind, String, usize);

struct Done {
    key: Key,
    cmd: String,
    result: Result<Vec<Line>, Failure>,
}

pub struct Previewer {
    markdown: Option<String>,
    diff: Option<String>,
    cache: HashMap<Key, Slot>,
    /// Commands the status bar has already complained about.
    reported: HashSet<String>,
    /// Commands that are not installed.
    missing: HashSet<String>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Previewer {
    pub fn new(p: &Previewers) -> Previewer {
        let (tx, rx) = channel();
        let set = |c: &Option<String>| c.clone().filter(|c| !c.trim().is_empty());
        Previewer {
            markdown: set(&p.markdown),
            // Diffs go to the diff previewer, or the text one.
            diff: set(&p.diff).or_else(|| set(&p.text)),
            cache: HashMap::new(),
            reported: HashSet::new(),
            missing: HashSet::new(),
            tx,
            rx,
        }
    }

    fn command(&self, kind: BodyKind) -> Option<&String> {
        match kind {
            BodyKind::Markdown => self.markdown.as_ref(),
            BodyKind::Diff => self.diff.as_ref(),
        }
    }

    /// The external rendering of `body` at `width`, when it is ready. The first call starts it.
    pub fn lines(&mut self, body: &Body, width: usize) -> Option<Vec<Line>> {
        let cmd = self.command(body.kind)?.clone();
        let key = (body.kind, body.key.clone(), width);
        match self.cache.get(&key) {
            Some(Slot::Ready(l)) => return Some(l.clone()),
            Some(Slot::Running | Slot::Failed) => return None,
            None => {}
        }
        // A command that is not there will not appear while the view runs.
        if self.missing.contains(&cmd) {
            return None;
        }
        self.cache.insert(key.clone(), Slot::Running);
        let tx = self.tx.clone();
        let text = body.text.clone();
        std::thread::Builder::new()
            .name("dots-tui-preview".into())
            .spawn(move || {
                let result = run(&cmd, &text, width);
                let _ = tx.send(Done { key, cmd, result });
            })
            .ok()?;
        None
    }

    /// Take in finished renderings. Returns the status bar messages (each command once).
    pub fn pump(&mut self) -> (bool, Vec<String>) {
        let mut any = false;
        let mut msgs = Vec::new();
        while let Ok(d) = self.rx.try_recv() {
            any = true;
            match d.result {
                Ok(lines) => {
                    self.cache.insert(d.key, Slot::Ready(lines));
                }
                Err(f) => {
                    self.cache.insert(d.key, Slot::Failed);
                    if f == Failure::NotFound {
                        self.missing.insert(d.cmd.clone());
                    }
                    if self.reported.insert(d.cmd.clone()) {
                        let name = d.cmd.split_whitespace().next().unwrap_or("").to_string();
                        msgs.push(match f {
                            Failure::NotFound => format!("previewer not found: {name}"),
                            Failure::Failed(why) => format!("previewer failed: {name} ({why})"),
                        });
                    }
                }
            }
        }
        (any, msgs)
    }

    /// Something is still rendering.
    pub fn busy(&self) -> bool {
        self.cache.values().any(|s| matches!(s, Slot::Running))
    }
}

/// Run a previewer command line: split like a shell, `{width}` replaced, `text` on stdin.
pub fn run(cmd: &str, text: &str, width: usize) -> Result<Vec<Line>, Failure> {
    let words = shlex::split(cmd).ok_or_else(|| Failure::Failed("unclosed quote".into()))?;
    let words: Vec<String> = words
        .iter()
        .map(|w| w.replace("{width}", &width.to_string()))
        .collect();
    let Some((prog, args)) = words.split_first() else {
        return Err(Failure::Failed("empty command".into()));
    };
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                Failure::NotFound
            } else {
                Failure::Failed(e.to_string())
            }
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        let text = text.to_string();
        // Written from another thread, so a previewer that prints before reading all of its
        // input cannot block on a full pipe.
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let out = child
        .wait_with_output()
        .map_err(|e| Failure::Failed(e.to_string()))?;
    if !out.status.success() {
        return Err(Failure::Failed(match out.status.code() {
            Some(c) => format!("exit {c}"),
            None => "killed".into(),
        }));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if text.trim().is_empty() {
        return Err(Failure::Failed("no output".into()));
    }
    let mut lines = crate::ansi::to_lines(&text);
    // Leading and trailing blank lines are the previewer's margins, not content.
    while lines.first().is_some_and(|l| l.text().trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.text().trim().is_empty()) {
        lines.pop();
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_gets_the_body_and_the_width() {
        let lines = run(
            "sh -c 'printf \"\\033[31mw={width}\\033[0m \"; cat'",
            "hello\n",
            42,
        )
        .unwrap();
        assert_eq!(lines[0].text(), "w=42 hello");
        assert_eq!(
            lines[0].spans[0].tok,
            crate::theme::Tok::Fg(ratatui::style::Color::Red)
        );
    }

    #[test]
    fn missing_and_failing_commands() {
        assert_eq!(
            run("dots-no-such-previewer -", "x", 10),
            Err(Failure::NotFound)
        );
        assert!(matches!(
            run("sh -c 'exit 3'", "x", 10),
            Err(Failure::Failed(_))
        ));
    }
}
