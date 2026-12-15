//! Which small model helps a large one write faster (ADR 0020).

/// A model as the rule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub id: i64,
    /// What names its tokenizer; empty when the header names none.
    pub vocab: &'a str,
    pub size_bytes: u64,
    /// It is loaded with a projector to read images.
    pub reads_images: bool,
}

/// A helper may be at most this fraction of the large model's file: it costs a pass of its
/// own per guess.
const MAX_SHARE: u64 = 5;

/// The helper for `target` among `models`: the same tokenizer, at most a fifth of its size,
/// neither of them reading images; the smallest, then the lowest id.
pub fn pick_helper<'a>(target: &Candidate<'_>, models: &[Candidate<'a>]) -> Option<Candidate<'a>> {
    if target.vocab.is_empty() || target.reads_images {
        return None;
    }
    models
        .iter()
        .filter(|m| {
            m.id != target.id
                && !m.reads_images
                && m.vocab == target.vocab
                && m.size_bytes > 0
                && m.size_bytes.saturating_mul(MAX_SHARE) <= target.size_bytes
        })
        .min_by_key(|m| (m.size_bytes, m.id))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const QWEN: &str = "gpt2/qwen2/151936/151387/151643/151645";

    fn model(id: i64, vocab: &str, gb: f64) -> Candidate<'_> {
        Candidate {
            id,
            vocab,
            size_bytes: (gb * 1e9) as u64,
            reads_images: false,
        }
    }

    #[test]
    fn the_smallest_model_with_the_same_tokenizer_helps() {
        let target = model(1, QWEN, 9.0);
        let models = [
            target,
            model(2, QWEN, 1.8),
            model(3, QWEN, 0.64),
            model(4, "gpt2/llama-bpe/128256/280147/128000/128009", 0.5),
        ];
        assert_eq!(pick_helper(&target, &models).map(|m| m.id), Some(3));
    }

    #[test]
    fn a_helper_is_at_most_a_fifth_of_the_model() {
        let target = model(1, QWEN, 2.5);
        assert_eq!(pick_helper(&target, &[target, model(2, QWEN, 0.64)]), None);
        let target = model(1, QWEN, 3.2);
        assert!(pick_helper(&target, &[target, model(2, QWEN, 0.64)]).is_some());
    }

    #[test]
    fn models_reading_images_neither_get_nor_give_help() {
        let mut target = model(1, QWEN, 9.0);
        let mut helper = model(2, QWEN, 0.64);
        helper.reads_images = true;
        assert_eq!(pick_helper(&target, &[helper]), None);
        helper.reads_images = false;
        target.reads_images = true;
        assert_eq!(pick_helper(&target, &[helper]), None);
    }

    #[test]
    fn an_unnamed_tokenizer_never_pairs() {
        let target = model(1, "", 9.0);
        assert_eq!(pick_helper(&target, &[model(2, "", 0.5)]), None);
        let target = model(1, QWEN, 9.0);
        assert_eq!(pick_helper(&target, &[model(2, "", 0.5)]), None);
    }

    #[test]
    fn a_tie_goes_to_the_lower_id() {
        let target = model(1, QWEN, 9.0);
        let models = [model(7, QWEN, 0.64), model(3, QWEN, 0.64)];
        assert_eq!(pick_helper(&target, &models).map(|m| m.id), Some(3));
    }
}
