//! Local disclosure choices for main-thread Thought rows. Never store their text.
use nuo_view::model::document::TranscriptMessage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

#[derive(Default, Serialize, Deserialize)]
struct Choices {
    expanded: bool,
    // Transcript ids are regenerated on attach. Positions survive a history rebuild.
    rows: BTreeMap<u64, BTreeMap<u64, bool>>,
}

#[derive(Default)]
pub(crate) struct Thoughts {
    directory: Option<PathBuf>,
    threads: HashMap<String, Choices>,
}

impl Thoughts {
    pub(crate) fn local() -> Self {
        let root = nuo_host::paths::for_app(nuo_host::paths::CLI_APP_NAME).state_dir;
        let scope = nuo_host::paths::get().db_file();
        Self::at(root.join("thoughts").join(format!(
            "{:x}",
            Sha256::digest(scope.as_os_str().as_encoded_bytes())
        )))
    }

    fn at(directory: PathBuf) -> Self {
        Self {
            directory: Some(directory),
            ..Self::default()
        }
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        Some(
            self.directory
                .as_ref()?
                .join(format!("{:x}.json", Sha256::digest(id.as_bytes()))),
        )
    }

    pub(crate) fn forget(&mut self, id: &str) {
        self.threads.remove(id);
        if let Some(path) = self.path(id)
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not remove Thought settings");
        }
    }

    fn load(&mut self, id: &str) -> Option<&Choices> {
        if id.is_empty() {
            return None;
        }
        if !self.threads.contains_key(id) {
            let bytes = std::fs::read(self.path(id)?).ok()?;
            self.threads
                .insert(id.to_owned(), serde_json::from_slice(&bytes).ok()?);
        }
        self.threads.get(id)
    }

    pub(crate) fn restore(&mut self, id: &str, messages: &mut [TranscriptMessage]) {
        let Some(saved) = self.load(id) else { return };
        for message in messages {
            if message.reasoning_expanded().is_none() {
                continue;
            }
            let expanded = message
                .turn_position()
                .and_then(|(round, turn)| saved.rows.get(&round)?.get(&turn))
                .copied()
                .unwrap_or(saved.expanded);
            message.set_reasoning_expanded(expanded);
        }
    }

    pub(crate) fn remember(&mut self, id: &str, messages: &[TranscriptMessage], index: usize) {
        if id.is_empty() {
            return;
        }
        let Some(expanded) = messages
            .get(index)
            .and_then(TranscriptMessage::reasoning_expanded)
        else {
            return;
        };
        let path = self.path(id);
        let saved = self.threads.entry(id.to_owned()).or_default();
        saved.expanded = expanded;
        // Freeze existing rows, including ones that inherited the previous default.
        for message in messages {
            if let (Some((round, turn)), Some(open)) =
                (message.turn_position(), message.reasoning_expanded())
            {
                saved.rows.entry(round).or_default().insert(turn, open);
            }
        }
        if let Some(path) = path
            && let Err(error) = nuo_host::fsutil::atomic_write_json(&path, saved)
        {
            tracing::warn!(%error, "could not persist Thought settings");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::event_loop::{apply::apply_transcript_for, mutations::TranscriptEdit};
    use crate::shell::{focus::Focus, keymap::Key, tests::new_app_for_relay_tests};
    use nuo_view::model::layout::InteractiveTarget;

    fn row(round: u64) -> TranscriptMessage {
        TranscriptMessage::reasoning("private text")
            .with_round(round)
            .with_turn(1)
    }

    fn delta(round: u64) -> TranscriptEdit {
        TranscriptEdit::ReasoningDelta {
            round: Some(round),
            turn: Some(1),
            delta: "private text".into(),
            created: Some(row(round)),
        }
    }

    fn states(messages: &[TranscriptMessage]) -> Vec<bool> {
        messages
            .iter()
            .filter_map(TranscriptMessage::reasoning_expanded)
            .collect()
    }

    #[test]
    fn mouse_and_keyboard_change_only_future_thoughts_in_their_thread() {
        let mut app = new_app_for_relay_tests();
        apply_transcript_for(&mut app, None, delta(1));
        apply_transcript_for(&mut app, None, delta(2));
        assert_eq!(states(&app.threads.messages), [false, false]);

        let mut messages = std::mem::take(&mut app.threads.messages);
        assert!(app.toggle_step_pinned(&mut messages, 1));
        app.threads.messages = messages;
        apply_transcript_for(&mut app, None, delta(3));
        assert_eq!(states(&app.threads.messages), [false, true, true]);

        app.threads.activate("other");
        apply_transcript_for(&mut app, None, delta(1));
        assert_eq!(states(&app.threads.messages), [false]);
        apply_transcript_for(&mut app, Some("test-session"), delta(4));
        app.threads.activate("test-session");
        assert_eq!(states(&app.threads.messages), [false, true, true, true]);
        app.threads.focus = Focus::at(InteractiveTarget::reasoning(2));
        app.dispatch_focused_target_key(Key::ENTER);
        apply_transcript_for(&mut app, None, delta(5));
        assert_eq!(
            states(&app.threads.messages),
            [false, true, false, true, false]
        );
    }

    #[test]
    fn restart_recovers_per_row_state_after_rebase_and_forgets_on_deletion() {
        let temp = tempfile::tempdir().unwrap();
        let store = || Thoughts::at(temp.path().to_owned());
        let mut messages = vec![row(8), row(9)];
        messages[1].pin_reasoning_expanded(true);
        store().remember("test-session", &messages, 1);
        let path = store().path("test-session").unwrap();
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("private text")
        );

        let mut app = new_app_for_relay_tests();
        app.surfaces.thoughts = store();
        apply_transcript_for(
            &mut app,
            None,
            TranscriptEdit::ReplaceAll {
                messages: vec![row(1), row(2)],
            },
        );
        apply_transcript_for(
            &mut app,
            None,
            TranscriptEdit::RebaseRounds { round_counter: 9 },
        );
        apply_transcript_for(&mut app, None, delta(10));
        assert_eq!(states(&app.threads.messages), [false, true, true]);
        app.surfaces.thoughts.forget("test-session");
        assert!(!path.exists());
        assert!(app.surfaces.thoughts.load("test-session").is_none());
    }
}
