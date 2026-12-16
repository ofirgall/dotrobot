//! Asking the user to approve a review: the summary, `v` to open a script in the pager, then
//! the confirmation (terminal-ui "Viewing a script before confirming").

use std::io::{BufRead, Write};

use dots_core::{Block, Diagnostic};
use dots_ui::{Blocks, Ui, page};

use crate::review::Review;

/// What the user (or `--yes`) decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Nothing new or changed needs approval (or `trust = "trusted"`): carry on.
    NotNeeded,
    Accepted,
    Declined,
}

/// The terminal side of the prompt; tests drive it with a script.
pub trait ReviewIo {
    /// Can the user be asked (a TTY, no `--no-input`)?
    fn can_prompt(&self) -> bool;
    fn show(&mut self, blocks: &[Block]);
    /// Show long text: in the pager when it is longer than the screen, else inline.
    fn page(&mut self, text: &str);
    /// Ask one line; `None` at end of input.
    fn ask(&mut self, prompt: &str) -> Option<String>;
}

/// Decide a review.
///
/// - Nothing to approve (nothing new or changed, or `trust = "trusted"`): `NotNeeded`.
/// - `yes`: `Accepted`, without asking (the caller still prints [`Review::blocks`]).
/// - No terminal to ask on: the error `review-required`, with the count of items to read.
/// - Otherwise show the review and ask; `v` (or `v 2`) opens a script in the pager and the
///   question comes back. The default answer is no.
pub fn confirm(review: &Review, io: &mut dyn ReviewIo, yes: bool) -> Result<Decision, Diagnostic> {
    if !review.needs_confirmation() {
        return Ok(Decision::NotNeeded);
    }
    if yes {
        return Ok(Decision::Accepted);
    }
    if !io.can_prompt() {
        return Err(Diagnostic::from_code(
            "review-required",
            &[
                ("source", &review.source),
                ("count", &review.to_confirm().count().to_string()),
            ],
        ));
    }
    io.show(&review.blocks());
    let viewable = review.viewable();
    loop {
        let q = if viewable.is_empty() {
            "Run this code? [y/N] "
        } else {
            "Run this code? [y/N/v to view] "
        };
        let Some(answer) = io.ask(q) else {
            return Ok(Decision::Declined);
        };
        let answer = answer.trim().to_ascii_lowercase();
        match answer.as_str() {
            "y" | "yes" => return Ok(Decision::Accepted),
            "" | "n" | "no" => return Ok(Decision::Declined),
            _ => {}
        }
        let Some(rest) = answer.strip_prefix('v') else {
            continue;
        };
        let rest = rest.trim();
        let pick = if rest.is_empty() {
            if viewable.len() == 1 {
                Some(1)
            } else {
                io.ask(&format!("Which one? [1-{}] ", viewable.len()))
                    .and_then(|s| s.trim().parse::<usize>().ok())
            }
        } else {
            rest.parse::<usize>().ok()
        };
        match pick
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| viewable.get(n))
        {
            Some(item) => io.page(&review.view_text(item)),
            None => io.page("no such item\n"),
        }
    }
}

/// The real terminal: the review and the question go to stderr (stdout stays for the
/// command's own output), long scripts to the pager.
pub struct TtyIo<'a> {
    pub ui: &'a Ui,
    pub interactive: bool,
}

impl ReviewIo for TtyIo<'_> {
    fn can_prompt(&self) -> bool {
        self.interactive
    }

    fn show(&mut self, blocks: &[Block]) {
        dots_ui::phase::finish();
        let text = Blocks::new(self.ui).blocks(blocks);
        let _ = std::io::stderr().write_all(text.as_bytes());
    }

    fn page(&mut self, text: &str) {
        // Whatever is paged came from a source: show control characters instead of acting on them.
        let text = dots_core::text::visible(text);
        if !page(self.ui, &text) {
            let _ = std::io::stderr().write_all(text.as_bytes());
        }
    }

    fn ask(&mut self, prompt: &str) -> Option<String> {
        let mut err = std::io::stderr();
        let _ = write!(err, "{prompt}");
        let _ = err.flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line),
        }
    }
}
