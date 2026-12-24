//! The model architectures the pinned llama.cpp build knows (ADR 0025), from the table in its
//! `src/llama-arch.cpp`. They change with the build in `package.rs`.

/// What the pinned build can do with a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// It writes text.
    Chats,
    /// It loads, for something other than a chat: embeddings, speech, images, helping
    /// another model, or text by diffusion, which the server does not do.
    OtherUse,
    Unknown,
}

/// What the runtime can do with a model of `architecture`, as its header names it.
pub fn support(architecture: &str) -> Support {
    if CHAT.contains(&architecture) {
        Support::Chats
    } else if OTHER.contains(&architecture) {
        Support::OtherUse
    } else {
        Support::Unknown
    }
}

const OTHER: &[&str] = &[
    "clip",
    "bert",
    "modern-bert",
    "nomic-bert",
    "nomic-bert-moe",
    "neo-bert",
    "jina-bert-v2",
    "jina-bert-v3",
    "eurobert",
    "gemma-embedding",
    "gemma-embedding2",
    "llama-embed",
    "t5encoder",
    "wavtokenizer-dec",
    "pockettts",
    "qwen3tts",
    "kokoro",
    "moshi",
    "zonos3",
    "tiny-voca",
    "gemma4-assistant",
    "eagle3",
    "dflash",
    "dream",
    "llada",
    "llada-moe",
    "rnd1",
];

const CHAT: &[&str] = &[
    "llama",
    "llama4",
    "deci",
    "falcon",
    "grok",
    "gpt2",
    "gptj",
    "gptneox",
    "mpt",
    "baichuan",
    "starcoder",
    "refact",
    "bloom",
    "stablelm",
    "qwen",
    "qwen2",
    "qwen2moe",
    "qwen2vl",
    "sensenova_u1",
    "qwen3",
    "flint",
    "qwen3moe",
    "clover_moe",
    "qwen3next",
    "qwen3vl",
    "qwen3vlmoe",
    "qwen35",
    "qwen35moe",
    "clef",
    "clef-omni",
    "vllm-decision2",
    "qwen4exp",
    "phi2",
    "phi3",
    "phimoe",
    "plamo",
    "plamo2",
    "plamo3",
    "codeshell",
    "orion",
    "internlm2",
    "minicpm",
    "minicpm3",
    "gemma",
    "gemma2",
    "gemma3",
    "gemma3n",
    "gemma4",
    "starcoder2",
    "mamba",
    "mamba2",
    "maple",
    "jamba",
    "falcon-h1",
    "xverse",
    "command-r",
    "cohere2",
    "cohere2moe",
    "dbrx",
    "olmo",
    "olmo2",
    "olmoe",
    "muse-glimmer",
    "muse-spark",
    "openelm",
    "arctic",
    "deepseek",
    "deepseek2",
    "deepseek2-ocr",
    "deepseek32",
    "deepseek4",
    "deepseek41",
    "xing4_0",
    "chatglm",
    "glm4",
    "glm4moe",
    "glm-dsa",
    "bitnet",
    "t5",
    "jais",
    "jais2",
    "nemotron",
    "nemotron_h",
    "nemotron_h_moe",
    "metis16",
    "exaone",
    "exaone4",
    "exaone-moe",
    "rwkv6",
    "rwkv6qwen2",
    "rwkv7",
    "arwkv7",
    "granite",
    "granitemoe",
    "granitehybrid",
    "graniteswitch",
    "granite_swa",
    "chameleon",
    "plm",
    "bailingmoe",
    "bailingmoe2",
    "bailingmoe3",
    "dots1",
    "dots3note",
    "arcee",
    "afmoe",
    "minicpm5_moe",
    "laguna",
    "ernie4_5",
    "ernie4_5-moe",
    "hunyuan-moe",
    "hunyuan-dense",
    "hunyuan_vl",
    "hy_v3",
    "hy_v4",
    "hy_v4_flash",
    "smollm3",
    "gpt-oss",
    "lfm2",
    "lfm2moe",
    "lfm3",
    "zaya1",
    "smallthinker",
    "seed_oss",
    "grovemoe",
    "apertus",
    "minimax-01",
    "hrm_text",
    "limite",
    "minimax-m2",
    "minimax-m3",
    "cogvlm",
    "pangu-embedded",
    "mistral3",
    "mistral4",
    "mistral-large4",
    "paddleocr",
    "mimo2",
    "step35",
    "spark2_5",
    "maincoder",
    "maion-coder",
    "kimi-linear",
    "kimi-k3",
    "kimi-k31",
    "raon1",
    "glm5-next",
    "talkie",
    "mellum",
    "nanbeige",
    "k2-horizon",
    "beam",
    "ergo",
    "kolibri1",
    "ricursive",
    "inkling2",
    "inkling2_loop",
    "domynedge",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn architectures_are_told_apart() {
        assert_eq!(support("qwen3"), Support::Chats);
        assert_eq!(support("clip"), Support::OtherUse);
        assert_eq!(support("sdxl"), Support::Unknown);
        assert!(OTHER.iter().all(|a| !CHAT.contains(a)));
    }

    /// Run with a runtime of the pinned build: `LITEBRISK_TEST_RUNTIME_DIR=<folder>`.
    #[test]
    #[ignore = "needs an unpacked runtime"]
    fn the_pinned_build_knows_every_architecture() {
        let folder = std::env::var_os("LITEBRISK_TEST_RUNTIME_DIR").expect("a runtime folder");
        let library = std::fs::read(std::path::Path::new(&folder).join("llama.dll")).unwrap();
        let known = |name: &str| {
            let text = [name.as_bytes(), b"\0"].concat();
            library.windows(text.len()).any(|w| w == text)
        };
        for name in CHAT.iter().chain(OTHER) {
            assert!(known(name), "{name}");
        }
    }
}
