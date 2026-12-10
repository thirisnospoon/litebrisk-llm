//! What llama.cpp's numeric codes mean: tensor types (`ggml_type`) and the file's overall
//! quantization (`llama_ftype`).

use crate::Error;

/// Elements per block and bytes per block for each `ggml_type` this reader knows.
fn block(ggml_type: u32) -> Option<(u64, u64)> {
    Some(match ggml_type {
        0 => (1, 4),      // F32
        1 => (1, 2),      // F16
        2 => (32, 18),    // Q4_0
        3 => (32, 20),    // Q4_1
        6 => (32, 22),    // Q5_0
        7 => (32, 24),    // Q5_1
        8 => (32, 34),    // Q8_0
        9 => (32, 36),    // Q8_1
        10 => (256, 84),  // Q2_K
        11 => (256, 110), // Q3_K
        12 => (256, 144), // Q4_K
        13 => (256, 176), // Q5_K
        14 => (256, 210), // Q6_K
        15 => (256, 292), // Q8_K
        16 => (256, 66),  // IQ2_XXS
        17 => (256, 74),  // IQ2_XS
        18 => (256, 98),  // IQ3_XXS
        19 => (256, 50),  // IQ1_S
        20 => (32, 18),   // IQ4_NL
        21 => (256, 110), // IQ3_S
        22 => (256, 82),  // IQ2_S
        23 => (256, 136), // IQ4_XS
        24 => (1, 1),     // I8
        25 => (1, 2),     // I16
        26 => (1, 4),     // I32
        27 => (1, 8),     // I64
        28 => (1, 8),     // F64
        29 => (256, 56),  // IQ1_M
        30 => (1, 2),     // BF16
        34 => (256, 54),  // TQ1_0
        35 => (256, 66),  // TQ2_0
        39 => (32, 17),   // MXFP4
        _ => return None,
    })
}

/// Bytes a tensor of this type and shape takes, or `None` for a type this reader does not
/// know. Rows must hold whole blocks.
pub(crate) fn tensor_bytes(ggml_type: u32, shape: &[u64; 4]) -> Option<Result<u64, Error>> {
    let (block_len, block_bytes) = block(ggml_type)?;
    let row = shape[0];
    if !row.is_multiple_of(block_len) {
        return Some(Err(Error::Malformed(
            "a tensor row does not hold whole blocks",
        )));
    }
    let bytes = shape[1..]
        .iter()
        .try_fold((row / block_len).checked_mul(block_bytes), |n, &d| {
            Some(n?.checked_mul(d))
        })
        .flatten();
    Some(bytes.ok_or(Error::Malformed("a tensor is impossibly large")))
}

/// How the weights of the whole file are quantized, as `general.file_type` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileType(u32);

/// llama.cpp sets this bit when it guessed the type of an old file.
const GUESSED: u32 = 1024;

impl FileType {
    pub fn from_raw(raw: u32) -> Option<Self> {
        let ty = Self(raw & !GUESSED);
        ty.label().map(|_| ty)
    }

    /// The name people know it by, such as "Q4_K_M".
    pub fn label(self) -> Option<&'static str> {
        Some(match self.0 {
            0 => "F32",
            1 => "F16",
            2 => "Q4_0",
            3 => "Q4_1",
            7 => "Q8_0",
            8 => "Q5_0",
            9 => "Q5_1",
            10 => "Q2_K",
            11 => "Q3_K_S",
            12 => "Q3_K_M",
            13 => "Q3_K_L",
            14 => "Q4_K_S",
            15 => "Q4_K_M",
            16 => "Q5_K_S",
            17 => "Q5_K_M",
            18 => "Q6_K",
            19 => "IQ2_XXS",
            20 => "IQ2_XS",
            21 => "Q2_K_S",
            22 => "IQ3_XS",
            23 => "IQ3_XXS",
            24 => "IQ1_S",
            25 => "IQ4_NL",
            26 => "IQ3_S",
            27 => "IQ3_M",
            28 => "IQ2_S",
            29 => "IQ2_M",
            30 => "IQ4_XS",
            31 => "IQ1_M",
            32 => "BF16",
            36 => "TQ1_0",
            37 => "TQ2_0",
            38 => "MXFP4_MOE",
            _ => return None,
        })
    }
}
