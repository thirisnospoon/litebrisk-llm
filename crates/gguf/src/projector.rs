//! Projectors: the files that let a model read images (docs/adr/0014-images-in-chats.md).

use crate::{Header, Value};

/// Whether `name` is named like a projector: `mmproj*.gguf`, in any case.
pub fn is_projector_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("mmproj") && lower.ends_with(".gguf")
}

/// Which of several projectors to take, lower first: F16, then BF16, then Q8_0, then the
/// rest. Ties go to the smaller file.
pub fn projector_preference(name: &str) -> u8 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("bf16") {
        1
    } else if lower.contains("f16") {
        0
    } else if lower.contains("q8") {
        2
    } else {
        3
    }
}

impl Header {
    /// For a projector with a vision encoder, the width of what it hands the model, when
    /// the file says; `None` for anything else.
    pub fn vision_projector(&self) -> Option<Option<u64>> {
        if self.architecture() != Some("clip") {
            return None;
        }
        let vision = match self.get("clip.has_vision_encoder") {
            Some(Value::Bool(has)) => *has,
            // Older files say nothing; a vision encoder has an image size.
            None => self.get("clip.vision.image_size").is_some(),
            Some(_) => false,
        };
        vision.then(|| {
            self.get("clip.vision.projection_dim")
                .and_then(Value::as_u64)
        })
    }

    /// The width of the model's embeddings, which a projector's output must match.
    pub fn embedding_length(&self) -> Option<u64> {
        let arch = self.architecture()?;
        self.get(&format!("{arch}.embedding_length"))?.as_u64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(metadata: &[(&str, Value)]) -> Header {
        Header {
            version: 3,
            metadata: metadata
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            tensor_count: 0,
            parameters: 0,
            data_offset: 0,
            data_bytes: Some(0),
        }
    }

    #[test]
    fn projectors_are_told_by_name_and_header() {
        assert!(is_projector_name("mmproj-F16.gguf"));
        assert!(is_projector_name("MMPROJ-model-q8_0.GGUF"));
        assert!(!is_projector_name("model-mmproj.gguf"));
        assert!(!is_projector_name("mmproj.bin"));

        let clip = |extra: &[(&str, Value)]| {
            let mut all = vec![("general.architecture", Value::String("clip".into()))];
            all.extend_from_slice(extra);
            header(&all)
        };
        assert_eq!(
            clip(&[
                ("clip.has_vision_encoder", Value::Bool(true)),
                ("clip.vision.projection_dim", Value::U32(576)),
            ])
            .vision_projector(),
            Some(Some(576))
        );
        // Audio only.
        assert_eq!(
            clip(&[("clip.has_vision_encoder", Value::Bool(false))]).vision_projector(),
            None
        );
        assert_eq!(
            clip(&[("clip.vision.image_size", Value::U32(336))]).vision_projector(),
            Some(None)
        );
        let llama = header(&[
            ("general.architecture", Value::String("llama".into())),
            ("llama.embedding_length", Value::U64(576)),
        ]);
        assert_eq!(llama.vision_projector(), None);
        assert_eq!(llama.embedding_length(), Some(576));
    }

    #[test]
    fn f16_comes_first_then_bf16_then_q8() {
        let mut names = [
            "mmproj-Q8_0.gguf",
            "mmproj-x.gguf",
            "mmproj-BF16.gguf",
            "mmproj-F16.gguf",
        ];
        names.sort_by_key(|n| projector_preference(n));
        assert_eq!(
            names,
            [
                "mmproj-F16.gguf",
                "mmproj-BF16.gguf",
                "mmproj-Q8_0.gguf",
                "mmproj-x.gguf"
            ]
        );
    }
}
