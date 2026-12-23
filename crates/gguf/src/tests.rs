use super::*;

/// Builds GGUF bytes field by field.
#[derive(Default)]
struct Gguf {
    bytes: Vec<u8>,
}

impl Gguf {
    fn new(version: u32, tensors: u64, keys: u64) -> Self {
        let mut g = Self::default();
        g.raw(b"GGUF").u32(version).u64(tensors).u64(keys);
        g
    }
    fn raw(&mut self, b: &[u8]) -> &mut Self {
        self.bytes.extend_from_slice(b);
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.raw(&v.to_le_bytes())
    }
    fn u64(&mut self, v: u64) -> &mut Self {
        self.raw(&v.to_le_bytes())
    }
    fn str(&mut self, s: &str) -> &mut Self {
        self.u64(s.len() as u64).raw(s.as_bytes())
    }
    fn kv_str(&mut self, k: &str, v: &str) -> &mut Self {
        self.str(k).u32(8).str(v)
    }
    fn kv_u32(&mut self, k: &str, v: u32) -> &mut Self {
        self.str(k).u32(4).u32(v)
    }
    fn tensor(&mut self, name: &str, shape: &[u64], ty: u32, offset: u64) -> &mut Self {
        self.str(name).u32(shape.len() as u32);
        for &d in shape {
            self.u64(d);
        }
        self.u32(ty).u64(offset)
    }
    fn read(&self) -> Result<Header, Error> {
        Header::read(&self.bytes[..])
    }
}

/// A small model: three keys and two tensors, one F32 and one Q8_0.
fn model() -> Gguf {
    let mut g = Gguf::new(3, 2, 6);
    g.kv_str("general.architecture", "qwen3")
        .kv_str("general.name", "Qwen3 0.6B")
        .kv_u32("general.file_type", 7)
        .kv_u32("qwen3.context_length", 40960)
        .str("tokenizer.ggml.tokens")
        .u32(9)
        .u32(8)
        .u64(3)
        .str("a")
        .str("bb")
        .str("ccc")
        .str("tokenizer.ggml.scores")
        .u32(9)
        .u32(6)
        .u64(3)
        .raw(&[0; 12]);
    g.tensor("token_embd.weight", &[64, 2], 0, 0)
        .tensor("blk.0.attn_q.weight", &[64, 4], 8, 512);
    g
}

#[test]
fn reads_metadata_and_the_tensor_table() {
    let h = model().read().unwrap();
    assert_eq!(h.version, 3);
    assert_eq!(h.architecture(), Some("qwen3"));
    assert_eq!(h.name(), Some("Qwen3 0.6B"));
    assert_eq!(h.file_type().and_then(FileType::label), Some("Q8_0"));
    assert_eq!(h.context_length(), Some(40960));
    assert_eq!(
        h.get("tokenizer.ggml.tokens"),
        Some(&Value::Array { element: 8, len: 3 })
    );
    assert_eq!(h.tensor_count, 2);
    assert_eq!(h.parameters, 128 + 256);
    assert_eq!(h.data_offset % 32, 0);
    assert!(h.data_offset >= model().bytes.len() as u64);
    // The Q8_0 tensor: 4 rows of 2 blocks of 34 bytes, starting at 512.
    assert_eq!(h.data_bytes, Some(512 + 4 * 2 * 34));
}

#[test]
fn stops_at_the_end_of_the_header() {
    let mut g = model();
    g.raw(&[0xAB; 4096]);
    assert!(g.read().is_ok());
}

#[test]
fn a_file_shorter_than_its_tensor_data_is_incomplete() {
    let h = model().read().unwrap();
    let full = h.data_offset + 512 + 272;
    assert!(h.check_len(full).is_ok());
    assert!(matches!(
        h.check_len(full - 1),
        Err(Error::Incomplete { needed, actual }) if needed == full && actual == full - 1
    ));
}

#[test]
fn an_unknown_tensor_type_leaves_the_size_unchecked() {
    let mut g = Gguf::new(3, 1, 0);
    g.tensor("t", &[8], 200, 0);
    let h = g.read().unwrap();
    assert_eq!(h.data_bytes, None);
    assert!(h.check_len(h.data_offset).is_ok());
}

#[test]
fn every_truncation_is_an_error_not_a_panic() {
    let bytes = model().bytes;
    for len in 0..bytes.len() {
        assert!(
            Header::read(&bytes[..len]).is_err(),
            "prefix of {len} bytes"
        );
    }
}

#[test]
fn refuses_what_is_not_gguf_or_too_old_or_too_new() {
    assert!(matches!(
        Header::read(&b"GGML\x03\0\0\0"[..]),
        Err(Error::NotGguf)
    ));
    for version in [0, 1, 4] {
        assert!(matches!(
            Gguf::new(version, 0, 0).read(),
            Err(Error::UnsupportedVersion(v)) if v == version
        ));
    }
}

#[test]
fn huge_stated_lengths_are_refused_before_anything_is_allocated() {
    let mut g = Gguf::new(3, 0, 1);
    g.u64(u64::MAX);
    assert!(matches!(g.read(), Err(Error::Malformed(_))));

    let mut g = Gguf::new(3, 0, 1);
    g.str("k").u32(8).u64(MAX_HEADER_BYTES);
    assert!(matches!(g.read(), Err(Error::HeaderTooLarge)));

    let mut g = Gguf::new(3, 0, 1);
    g.str("k").u32(9).u32(12).u64(u64::MAX / 4);
    assert!(matches!(g.read(), Err(Error::HeaderTooLarge)));

    assert!(matches!(
        Gguf::new(3, 0, u64::MAX).read(),
        Err(Error::Malformed(_))
    ));
    assert!(matches!(
        Gguf::new(3, u64::MAX, 0).read(),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn a_header_over_the_limit_is_refused() {
    // One string array whose elements together pass the limit.
    let mut g = Gguf::new(3, 0, 1);
    g.str("k").u32(9).u32(8).u64(3);
    let big = "x".repeat((MAX_HEADER_BYTES / 2) as usize);
    g.str(&big).str(&big);
    assert!(matches!(g.read(), Err(Error::HeaderTooLarge)));
}

#[test]
fn damaged_metadata_is_refused() {
    type Build = Box<dyn Fn(&mut Gguf)>;
    let cases: [(&str, Build); 6] = [
        (
            "unknown type",
            Box::new(|g| {
                g.str("k").u32(13);
            }),
        ),
        (
            "bool out of range",
            Box::new(|g| {
                g.str("k").u32(7).raw(&[2]);
            }),
        ),
        (
            "nested array",
            Box::new(|g| {
                g.str("k").u32(9).u32(9).u64(1);
            }),
        ),
        (
            "key not UTF-8",
            Box::new(|g| {
                g.u64(2).raw(&[0xC3, 0x28]).u32(0).raw(&[1]);
            }),
        ),
        (
            "alignment not a power of two",
            Box::new(|g| {
                g.kv_u32("general.alignment", 48);
            }),
        ),
        (
            "alignment of another type",
            Box::new(|g| {
                g.str("general.alignment").u32(10).u64(32);
            }),
        ),
    ];
    for (what, build) in cases {
        let mut g = Gguf::new(3, 0, 1);
        build(&mut g);
        assert!(matches!(g.read(), Err(Error::Malformed(_))), "{what}");
    }
}

#[test]
fn a_repeated_key_is_refused() {
    let mut g = Gguf::new(3, 0, 2);
    g.kv_str("general.name", "a").kv_str("general.name", "b");
    assert!(matches!(g.read(), Err(Error::Malformed(_))));
}

#[test]
fn damaged_tensor_entries_are_refused() {
    let cases: [(&str, &[u64], u32, u64); 5] = [
        ("no dimensions", &[], 0, 0),
        ("five dimensions", &[1, 1, 1, 1, 1], 0, 0),
        ("unaligned offset", &[8], 0, 4),
        ("partial block", &[33], 8, 0),
        ("overflowing shape", &[u64::MAX, 3], 0, 0),
    ];
    for (what, shape, ty, offset) in cases {
        let mut g = Gguf::new(3, 1, 0);
        g.tensor("t", shape, ty, offset);
        assert!(matches!(g.read(), Err(Error::Malformed(_))), "{what}");
    }
}

#[test]
fn a_custom_alignment_moves_the_data_start() {
    let mut g = Gguf::new(3, 1, 1);
    g.kv_u32("general.alignment", 4096).tensor("t", &[4], 0, 0);
    assert_eq!(g.read().unwrap().data_offset, 4096);
}

#[test]
fn file_types_ignore_the_guessed_bit_and_unknown_codes() {
    assert_eq!(
        FileType::from_raw(15 | 1024).and_then(FileType::label),
        Some("Q4_K_M")
    );
    assert_eq!(FileType::from_raw(4), None);
    assert_eq!(FileType::from_raw(9999), None);
}

#[test]
fn size_labels() {
    assert_eq!(count_label(596_049_920).as_deref(), Some("0.6B"));
    assert_eq!(count_label(1_003_000_000).as_deref(), Some("1B"));
    assert_eq!(count_label(8_030_000_000).as_deref(), Some("8B"));
    assert_eq!(count_label(70_550_000_000).as_deref(), Some("71B"));
    assert_eq!(count_label(135_000_000).as_deref(), Some("0.1B"));
    assert_eq!(count_label(42_000_000).as_deref(), Some("42M"));
    assert_eq!(count_label(1000), None);
}

#[test]
fn the_files_own_size_label_wins() {
    let mut g = Gguf::new(3, 0, 1);
    g.kv_str("general.size_label", "8x7B");
    assert_eq!(g.read().unwrap().size_label().as_deref(), Some("8x7B"));
}

/// Reads a real model file: `LITEBRISK_TEST_GGUF=<path> cargo test -p gguf -- --ignored`.
#[test]
#[ignore = "needs a model file"]
fn reads_a_real_model() {
    let path = std::env::var_os("LITEBRISK_TEST_GGUF").expect("LITEBRISK_TEST_GGUF");
    let file = std::fs::File::open(&path).unwrap();
    let len = file.metadata().unwrap().len();
    let h = Header::read(std::io::BufReader::new(file)).unwrap();
    h.check_len(len).unwrap();
    println!(
        "{:?} {:?} {:?} {:?} ctx {:?}, {} tensors, {} parameters, header {} bytes, data {:?}",
        h.name(),
        h.architecture(),
        h.size_label(),
        h.file_type().and_then(FileType::label),
        h.context_length(),
        h.tensor_count,
        h.parameters,
        h.data_offset,
        h.data_bytes
    );
}

fn tokenizer(pre: Option<&str>, tokens: u64, eos: Option<u32>) -> Header {
    let keys = 2 + u64::from(pre.is_some()) + u64::from(eos.is_some()) + 1;
    let mut g = Gguf::new(3, 0, keys);
    g.kv_str("tokenizer.ggml.model", "gpt2");
    if let Some(pre) = pre {
        g.kv_str("tokenizer.ggml.pre", pre);
    }
    g.str("tokenizer.ggml.tokens").u32(9).u32(8).u64(tokens);
    for i in 0..tokens {
        g.str(&format!("t{i}"));
    }
    g.kv_u32("tokenizer.ggml.bos_token_id", 1);
    if let Some(eos) = eos {
        g.kv_u32("tokenizer.ggml.eos_token_id", eos);
    }
    g.read().unwrap()
}

#[test]
fn the_vocabulary_is_named_by_its_tokenizer_fields() {
    let h = tokenizer(Some("qwen2"), 3, Some(2));
    assert_eq!(h.vocab().as_deref(), Some("gpt2/qwen2/3/-/1/2"));
    assert_eq!(
        tokenizer(None, 3, Some(2)).vocab().as_deref(),
        Some("gpt2/-/3/-/1/2")
    );
    assert_ne!(h.vocab(), tokenizer(Some("qwen2"), 4, Some(2)).vocab());
    assert_ne!(h.vocab(), tokenizer(Some("llama3"), 3, Some(2)).vocab());
}

#[test]
fn a_vocabulary_without_an_end_token_or_tokens_has_no_name() {
    assert_eq!(tokenizer(Some("qwen2"), 3, None).vocab(), None);
    assert_eq!(tokenizer(Some("qwen2"), 0, Some(2)).vocab(), None);
    assert_eq!(model().read().unwrap().vocab(), None);
}

#[test]
fn odd_tokenizer_names_are_not_used() {
    let long = "x".repeat(65);
    assert_eq!(
        tokenizer(Some(&long), 3, Some(2)).vocab().as_deref(),
        Some("gpt2/-/3/-/1/2")
    );
    assert_eq!(
        tokenizer(Some("qw\u{202e}en"), 3, Some(2))
            .vocab()
            .as_deref(),
        Some("gpt2/-/3/-/1/2")
    );
}

#[test]
fn the_authors_temperature_is_read_when_it_makes_sense() {
    let with = |value: f32| {
        let mut g = Gguf::new(3, 0, 1);
        g.str("general.sampling.temp")
            .u32(6)
            .raw(&value.to_le_bytes());
        g.read().unwrap().temperature()
    };
    assert_eq!(with(0.5), Some(0.5));
    assert_eq!(with(0.0), Some(0.0));
    for odd in [-1.0, 50.0, f32::NAN, f32::INFINITY] {
        assert_eq!(with(odd), None, "{odd}");
    }
    assert_eq!(model().read().unwrap().temperature(), None);
}
