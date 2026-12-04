//! Session-level AI title: domain vocabulary for thread title distillation.
//!
//! Pure domain types, input shaping, and post-processing live here in
//! `nuo-protocol`; stateless single-shot distillation runs through
//! `nuo_engine::HarnessTaskPipeline`; background task lifecycle, persistence,
//! and client notification are owned by `nuo-server`'s `thread_driver`
//!. There is no trait here because a title is a single concept
//! rather than a set of extensible dimensions — the shared logic is the pure
//! text policy on both sides of the model call: what excerpt it sees
//! ([`TITLE_EXCERPT_BUDGET_CHARS`], [`transcript_excerpt`]) and what a usable
//! title looks like ([`clean_title`]).
//!
//! ## Lifecycle
//!
//! Two states, one rule each:
//!
//! - **Automatic, once.** The driver's titler distills the *opening prompt* into
//!   a title the first time a fresh, visible user round is admitted while the
//!   thread has no title. It never revisits the decision: a stored title is
//!   terminal for automatic generation, so a manual or generated title is never
//!   silently replaced by a later background call (`[INV-TITLE-01]`, `[INV-TITLE-02]`).
//! - **Explicit, on request.** `/title` with no argument re-distills the
//!   *conversation itself* ([`transcript_excerpt`]) and replaces whatever title
//!   is stored; `/title <text>` sets one by hand. Because both are the user
//!   asking, they are the only writers allowed to overwrite an existing title —
//!   and they are the only reason "terminal" never traps a thread with a bad
//!   name.
//!
//! Nothing in this module decides *whether* to overwrite; that is the caller's
//! call, stated at the call site (`nuo-server`), not a flag threaded through
//! persistence.
use nuo_tool::message::{Message, Role};

/// Maximum character length of a generated title. Matches the constraint
/// encoded in the `TITLE` profile's system prompt. Titles
/// longer than this are hard-truncated with an ellipsis so the session picker
/// row stays bounded regardless of what the model returns.
pub const TITLE_MAX_LEN: usize = 50;

/// Character budget for the text a title distillation reads.
///
/// One budget for both inputs — the opening prompt and [`transcript_excerpt`]'s
/// projection of a whole conversation — because it answers one question: how
/// much text is a title worth paying for. A title is 3–7 words; a kilobyte is
/// already far past the point where more context changes it.
pub const TITLE_EXCERPT_BUDGET_CHARS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadTitle;

impl ThreadTitle {
    /// Maximum character length of a generated title.
    pub const MAX_LEN: usize = TITLE_MAX_LEN;

    /// Clean a raw model title output.
    pub fn clean(raw: &str) -> Option<String> {
        clean_title(raw)
    }
}

/// Turn a model's raw title response into a valid title string, or `None` when
/// there is nothing usable.
///
/// Post-processing mirrors the cleanup opencode applies (`prompt.ts`
/// `ensureTitle`): strip a surrounding code fence if the model wrapped its
/// answer, drop `<think>…</think>` reasoning blocks some models emit, take the
/// first non-empty trimmed line, and hard-cap at [`TITLE_MAX_LEN`] characters
/// (appending `…` on truncation). Returns `None` for an empty result so the
/// caller can leave the stored title untouched rather than storing an empty
/// string.
pub fn clean_title(raw: &str) -> Option<String> {
    // Drop <think>…</think> blocks (non-greedy, multi-line). Some local models
    // prepend reasoning despite the instruction to output only the title.
    let no_think = strip_think_blocks(raw);
    // Strip a single surrounding ``` fence (with optional language tag) so a
    // model that wrapped its output is still parsed.
    let unfenced = strip_code_fence(&no_think);
    // The title is the first non-empty line: a model that added a trailing
    // newline or a second sentence keeps only the headline.
    let line = unfenced
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let trimmed = line.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(truncate_title(trimmed))
}

/// What separates two turns inside an excerpt.
const TURN_SEPARATOR: &str = "\n\n";

/// Project a conversation onto a bounded, role-tagged excerpt suitable for
/// title distillation, or `None` when it holds no words yet.
///
/// The excerpt is **head plus tail**: the opening turn (what the thread was
/// asked to be about) and the newest turns (what it became). A middle-only
/// window would lose the subject; a head-only one would title every long thread
/// after its first sentence, which is precisely the case `/title` exists to fix.
///
/// Sizing is exact: the result never exceeds [`TITLE_EXCERPT_BUDGET_CHARS`]
/// characters. When the conversation does not fit, the head gets a third and the
/// tail the rest, and a single oversized newest turn is clipped rather than
/// dropped — the most recent words are the ones a title needs most.
///
/// Tool and system messages are skipped: a tool result can be a megabyte of file
/// contents and a system turn is harness boilerplate, neither of which is
/// *about* the conversation.
pub fn transcript_excerpt(messages: &[Message]) -> Option<String> {
    let turns: Vec<String> = messages.iter().filter_map(title_turn).collect();
    let head = turns.first()?;
    let total: usize = turns
        .iter()
        .map(|turn| turn.chars().count() + TURN_SEPARATOR.chars().count())
        .sum();
    if total <= TITLE_EXCERPT_BUDGET_CHARS {
        return Some(turns.join(TURN_SEPARATOR));
    }
    // A single turn *is* the whole conversation: it gets the whole budget,
    // because reserving space for a tail that does not exist would throw away
    // two thirds of the only words there are.
    if turns.len() == 1 {
        return Some(clip_chars(head, TITLE_EXCERPT_BUDGET_CHARS));
    }

    // Head first: it names the subject.
    let mut excerpt = clip_chars(head, TITLE_EXCERPT_BUDGET_CHARS / 3);
    let mut remaining = TITLE_EXCERPT_BUDGET_CHARS.saturating_sub(excerpt.chars().count());

    // Then the newest turns, walking backwards so what we keep is contiguous.
    let mut tail: Vec<String> = Vec::new();
    for turn in turns.iter().skip(1).rev() {
        let cost = turn.chars().count() + TURN_SEPARATOR.chars().count();
        if cost <= remaining {
            remaining -= cost;
            tail.push(turn.clone());
            continue;
        }
        // The newest turn is worth more than nothing: clip it into what is left.
        // Older turns are skipped entirely, so the tail never has a hole.
        let clipped = clip_chars(
            turn,
            remaining.saturating_sub(TURN_SEPARATOR.chars().count()),
        );
        if clipped.chars().count() > TURN_SEPARATOR.chars().count() {
            tail.push(clipped);
        }
        break;
    }
    if tail.is_empty() {
        return Some(excerpt);
    }
    tail.reverse();
    excerpt.push_str(TURN_SEPARATOR);
    excerpt.push_str(&tail.join(TURN_SEPARATOR));
    Some(excerpt)
}

/// One role-tagged conversation turn, or `None` when it carries no words a
/// title could be about.
fn title_turn(message: &Message) -> Option<String> {
    let label = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::System | Role::Tool => return None,
    };
    let content = message.content.trim();
    if content.is_empty() {
        return None;
    }
    Some(format!("{label}: {content}"))
}

/// Truncate to at most `budget` characters, marking the cut with `…`.
/// Multi-byte safe: the count is over `char`s, so no code point is split.
fn clip_chars(text: &str, budget: usize) -> String {
    if text.chars().count() <= budget {
        return text.to_string();
    }
    let mut out: String = text.chars().take(budget.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Hard-cap a title at [`TITLE_MAX_LEN`] characters, appending `…` when
/// truncated. Operates on `char` count so multi-byte content is not split
/// mid-codepoint.
fn truncate_title(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= TITLE_MAX_LEN {
        return text.to_string();
    }
    let mut out: String = chars
        .into_iter()
        .take(TITLE_MAX_LEN.saturating_sub(1))
        .collect();
    out.push('…');
    out
}

/// Remove non-greedy `<think>…</think>` spans. Repeated so multiple blocks are
/// all stripped. Leaves content outside the tags untouched.
fn strip_think_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        if let Some(start) = rest.find("<think>") {
            out.push_str(&rest[..start]);
            let after_open = &rest[start + "<think>".len()..];
            match after_open.find("</think>") {
                Some(end) => {
                    rest = &after_open[end + "</think>".len()..];
                }
                // Unterminated <think>: drop the rest, keep what we have.
                None => break,
            }
        } else {
            out.push_str(rest);
            break;
        }
    }
    out
}

/// Strip a single surrounding ``` fence if present (with an optional language
/// tag like ```json). Only the outermost fence is removed so nested content is
/// preserved.
fn strip_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(after_open) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    // Skip an optional language tag on the opening fence (```json).
    let after_tag = match after_open.find('\n') {
        Some(idx) => &after_open[idx + 1..],
        None => after_open,
    };
    if let Some(end) = after_tag.rfind("```") {
        after_tag[..end].trim()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_title_keeps_a_plain_answer() {
        assert_eq!(
            clean_title("Fix login button on mobile").as_deref(),
            Some("Fix login button on mobile")
        );
    }

    #[test]
    fn clean_title_takes_first_non_empty_line() {
        assert_eq!(
            clean_title("\n\n  Fix login button  \nsecond line").as_deref(),
            Some("Fix login button")
        );
    }

    #[test]
    fn clean_title_returns_none_for_whitespace_only() {
        assert!(clean_title("   \n\t  ").is_none());
    }

    #[test]
    fn clean_title_strips_code_fence_with_language_tag() {
        assert_eq!(
            clean_title("```json\n\"Refactor auth middleware\"\n```").as_deref(),
            Some("Refactor auth middleware")
        );
    }

    #[test]
    fn clean_title_strips_surrounding_quotes() {
        assert_eq!(
            clean_title("\"Debug failing CI tests\"").as_deref(),
            Some("Debug failing CI tests")
        );
    }

    #[test]
    fn clean_title_strips_leading_think_block() {
        let raw = "<think>the user wants auth</think>Auth middleware refactor";
        assert_eq!(
            clean_title(raw).as_deref(),
            Some("Auth middleware refactor")
        );
    }

    #[test]
    fn clean_title_strips_multiple_think_blocks() {
        let raw = "<think>a</think>Rate limiting<think>b</think>\nimplementation";
        assert_eq!(clean_title(raw).as_deref(), Some("Rate limiting"));
    }

    #[test]
    fn clean_title_drops_content_after_unterminated_think() {
        // Unterminated <think>: the trailing text is discarded, but earlier
        // content survives.
        assert_eq!(clean_title("Done <think>rambling").as_deref(), Some("Done"));
    }

    #[test]
    fn clean_title_truncates_overlong_with_ellipsis() {
        let long = "a".repeat(TITLE_MAX_LEN + 20);
        let out = clean_title(&long).expect("a title");
        let chars: Vec<char> = out.chars().collect();
        assert_eq!(chars.len(), TITLE_MAX_LEN);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn clean_title_does_not_truncate_at_boundary() {
        let exact: String = "a".repeat(TITLE_MAX_LEN);
        assert_eq!(clean_title(&exact).as_deref(), Some(exact.as_str()));
    }

    fn turn(role: Role, content: &str) -> Message {
        Message::new(role, content)
    }

    #[test]
    fn excerpt_is_none_when_the_conversation_has_no_words() {
        assert!(transcript_excerpt(&[]).is_none());
        // Tool output and harness system turns are not a subject.
        assert!(
            transcript_excerpt(&[
                turn(Role::System, "you are a helpful agent"),
                turn(Role::Tool, "fn main() {}"),
                turn(Role::User, "   "),
            ])
            .is_none()
        );
    }

    #[test]
    fn excerpt_keeps_short_conversations_whole() {
        let messages = [
            turn(Role::User, "why does the widget flicker?"),
            turn(Role::Assistant, "because the frame budget is exceeded"),
            turn(Role::Tool, "irrelevant"),
        ];
        assert_eq!(
            transcript_excerpt(&messages).as_deref(),
            Some(
                "user: why does the widget flicker?\n\n\
                 assistant: because the frame budget is exceeded"
            )
        );
    }

    #[test]
    fn excerpt_keeps_the_subject_and_the_newest_words_within_budget() {
        // 40 turns of a known size; the middle must be dropped, the head kept.
        let mut messages = vec![turn(Role::User, &"o".repeat(200))];
        for index in 0..40 {
            messages.push(turn(Role::User, &format!("{index:02}").repeat(60)));
        }
        let excerpt = transcript_excerpt(&messages).expect("a long conversation");
        assert!(
            excerpt.chars().count() <= TITLE_EXCERPT_BUDGET_CHARS,
            "excerpt overflowed the budget: {} chars",
            excerpt.chars().count()
        );
        assert!(
            excerpt.starts_with("user: ooo"),
            "the opening turn names the subject: {excerpt:.80?}"
        );
        assert!(
            excerpt.trim_end().ends_with(&"39".repeat(60)),
            "the newest turn is what the thread became: {excerpt:.80?}"
        );
        assert!(
            !excerpt.contains(&"20".repeat(60)),
            "the middle is dropped, not sampled"
        );
    }

    #[test]
    fn excerpt_clips_a_single_oversized_newest_turn_instead_of_dropping_it() {
        let messages = [
            turn(Role::User, "short opener"),
            turn(Role::Assistant, &"y".repeat(TITLE_EXCERPT_BUDGET_CHARS * 2)),
        ];
        let excerpt = transcript_excerpt(&messages).expect("a conversation");
        assert!(excerpt.chars().count() <= TITLE_EXCERPT_BUDGET_CHARS);
        assert!(excerpt.starts_with("user: short opener"));
        assert!(excerpt.contains('y'), "the newest turn must survive");
        assert!(excerpt.ends_with('…'), "a clipped turn says so");
    }

    #[test]
    fn excerpt_never_splits_a_multibyte_codepoint() {
        let messages = [turn(Role::User, &"中文标题".repeat(400))];
        let excerpt = transcript_excerpt(&messages).expect("a conversation");
        assert!(excerpt.chars().count() <= TITLE_EXCERPT_BUDGET_CHARS);
        assert!(excerpt.starts_with("user: 中文标题"));
    }

    #[test]
    fn a_single_oversized_turn_gets_the_whole_budget() {
        // With no tail to reserve space for, the head is the conversation.
        let messages = [turn(
            Role::User,
            &"z".repeat(TITLE_EXCERPT_BUDGET_CHARS * 3),
        )];
        let excerpt = transcript_excerpt(&messages).expect("a conversation");
        assert_eq!(excerpt.chars().count(), TITLE_EXCERPT_BUDGET_CHARS);
        assert!(excerpt.starts_with("user: zzz"));
        assert!(excerpt.ends_with('…'));
    }
}
