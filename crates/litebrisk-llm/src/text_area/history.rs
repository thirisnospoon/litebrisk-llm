//! What Ctrl+Z and Ctrl+Y go through: the edits themselves, not copies of the text.

/// Older steps are dropped past either limit.
const MAX_STEPS: usize = 200;
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct Step {
    at: usize,
    removed: String,
    inserted: String,
}

impl Step {
    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

/// How an edit was made, which decides whether it joins the step before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// A key, a paste or a cut.
    Hand,
    /// The input method begins composing.
    Composing,
    /// The input method replaces what it was composing.
    Recomposing,
}

#[derive(Debug, Default)]
pub(super) struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The next edit starts a step of its own.
    closed: bool,
}

fn one_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

impl History {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn record(&mut self, at: usize, removed: &str, inserted: &str, by: By) {
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        self.undone.clear();
        let joined = match by {
            By::Hand => !self.closed && self.join(at, removed, inserted),
            By::Composing => false,
            By::Recomposing => self.recompose(at, removed, inserted),
        };
        if !joined {
            self.done.push(Step {
                at,
                removed: removed.to_owned(),
                inserted: inserted.to_owned(),
            });
        }
        self.closed = by != By::Hand;
        let mut bytes: usize = self.done.iter().map(Step::bytes).sum();
        while self.done.len() > MAX_STEPS || (bytes > MAX_BYTES && self.done.len() > 1) {
            bytes -= self.done.remove(0).bytes();
        }
    }

    /// Typing goes back a word at a time, and a held Backspace or Delete at once.
    fn join(&mut self, at: usize, removed: &str, inserted: &str) -> bool {
        let Some(last) = self.done.last_mut() else {
            return false;
        };
        if removed.is_empty() {
            let Some(typed) = one_char(inserted).filter(|c| *c != '\n') else {
                return false;
            };
            let new_word = last.inserted.ends_with(char::is_whitespace) && !typed.is_whitespace();
            if last.inserted.is_empty() || new_word || last.at + last.inserted.len() != at {
                return false;
            }
            last.inserted.push(typed);
            return true;
        }
        if !inserted.is_empty() || !last.inserted.is_empty() || one_char(removed).is_none() {
            return false;
        }
        if at + removed.len() == last.at {
            last.at = at;
            last.removed.insert_str(0, removed);
            true
        } else if at == last.at {
            last.removed.push_str(removed);
            true
        } else {
            false
        }
    }

    fn recompose(&mut self, at: usize, removed: &str, inserted: &str) -> bool {
        let Some(last) = self.done.last_mut() else {
            return false;
        };
        if last.at != at || last.inserted != removed {
            return false;
        }
        inserted.clone_into(&mut last.inserted);
        if last.bytes() == 0 {
            self.done.pop();
        }
        true
    }

    /// Takes the last step back in `text`; returns where the cursor goes.
    pub(super) fn undo(&mut self, text: &mut String) -> Option<usize> {
        let step = self.done.pop()?;
        text.replace_range(step.at..step.at + step.inserted.len(), &step.removed);
        let cursor = step.at + step.removed.len();
        self.undone.push(step);
        self.closed = true;
        Some(cursor)
    }

    /// Makes the step last taken back again.
    pub(super) fn redo(&mut self, text: &mut String) -> Option<usize> {
        let step = self.undone.pop()?;
        text.replace_range(step.at..step.at + step.removed.len(), &step.inserted);
        let cursor = step.at + step.inserted.len();
        self.done.push(step);
        self.closed = true;
        Some(cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Field {
        text: String,
        history: History,
    }

    impl Field {
        fn edit(&mut self, at: usize, len: usize, new: &str, by: By) {
            let removed = self.text[at..at + len].to_owned();
            self.text.replace_range(at..at + len, new);
            self.history.record(at, &removed, new, by);
        }

        fn typed(&mut self, text: &str) {
            for c in text.chars() {
                self.edit(self.text.len(), 0, &c.to_string(), By::Hand);
            }
        }

        fn undo(&mut self) -> Option<usize> {
            self.history.undo(&mut self.text)
        }

        fn redo(&mut self) -> Option<usize> {
            self.history.redo(&mut self.text)
        }
    }

    #[test]
    fn typing_goes_back_a_word_at_a_time() {
        let mut f = Field::default();
        f.typed("привет, big мир");
        assert_eq!(f.undo(), Some("привет, big ".len()));
        assert_eq!(f.text, "привет, big ");
        f.undo();
        assert_eq!(f.text, "привет, ");
        assert_eq!(f.redo(), Some("привет, big ".len()));
        assert_eq!(f.text, "привет, big ");
        // Typing after going back drops what was taken back.
        f.typed("x");
        assert_eq!(f.redo(), None);
        f.undo();
        assert_eq!(f.text, "привет, big ");
    }

    #[test]
    fn a_held_backspace_and_a_cut_are_one_step_each() {
        let mut f = Field::default();
        f.edit(0, 0, "one two three", By::Hand);
        for at in [12, 11, 10] {
            f.edit(at, 1, "", By::Hand);
        }
        f.edit(0, 4, "", By::Hand);
        assert_eq!(f.text, "two th");
        f.undo();
        assert_eq!(f.text, "one two th");
        assert_eq!(f.undo(), Some(13));
        assert_eq!(f.text, "one two three");
        f.undo();
        assert_eq!(f.text, "");
        assert_eq!(f.undo(), None);
    }

    #[test]
    fn a_composition_is_one_step_and_a_cancelled_one_is_none() {
        let mut f = Field::default();
        f.typed("a");
        f.edit(1, 0, "n", By::Composing);
        f.edit(1, 1, "ni", By::Recomposing);
        f.edit(1, 2, "你", By::Recomposing);
        f.typed("b");
        f.undo();
        assert_eq!(f.text, "a你");
        f.undo();
        assert_eq!(f.text, "a");
        f.edit(1, 0, "n", By::Composing);
        f.edit(1, 1, "", By::Recomposing);
        f.undo();
        assert_eq!(f.text, "");
    }

    #[test]
    fn old_steps_go_first() {
        let mut f = Field::default();
        for _ in 0..MAX_STEPS + 50 {
            f.edit(0, 0, "ab", By::Hand);
        }
        assert_eq!(f.history.done.len(), MAX_STEPS);
        let big = "x".repeat(MAX_BYTES);
        f.edit(0, 0, &big, By::Hand);
        assert_eq!(f.history.done.len(), 1);
        f.undo();
        assert_eq!(f.text.len(), (MAX_STEPS + 50) * 2);
    }
}
