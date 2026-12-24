//! Reads the header of a GGUF file: its metadata and tensor table, up to where the tensor
//! data starts.
//!
//! The input is hostile: a downloaded or user-picked file, or bytes from the network. Every
//! count and length is checked before it is used, nothing is allocated from a size the
//! file states until that size is known to fit, and the header as a whole may not exceed
//! [`MAX_HEADER_BYTES`]. Large metadata arrays (the tokenizer's vocabulary) are skipped,
//! not stored.

mod parts;
mod projector;
mod types;

use std::io::{self, Read};

pub use parts::{MAX_PARTS, Part, is_addon_name, model_files, part_name};
pub use projector::{is_projector_name, projector_preference};
pub use types::FileType;

/// Headers seen in practice are a few MB, mostly the tokenizer; 64 MB leaves room for
/// large vocabularies while bounding what a hostile file can make us read.
pub const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_KEYS: u64 = 100_000;
const MAX_TENSORS: u64 = 1_000_000;
const MAX_KEY_LEN: u64 = 64 * 1024;
const MAX_TENSOR_NAME_LEN: u64 = 1024;
/// GGML_MAX_DIMS.
const MAX_DIMS: u32 = 4;
const MAX_ALIGNMENT: u32 = 1024 * 1024;
const DEFAULT_ALIGNMENT: u32 = 32;
/// Tokenizer type and pre-tokenizer names are short words such as `gpt2` and `qwen2`.
const MAX_VOCAB_PART: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a GGUF file")]
    NotGguf,
    #[error("GGUF version {0} is not supported")]
    UnsupportedVersion(u32),
    #[error("the header is larger than {} MB", MAX_HEADER_BYTES / (1024 * 1024))]
    HeaderTooLarge,
    #[error("the file ends inside its header")]
    EndsInHeader,
    #[error("the file is incomplete: it has {actual} bytes and needs {needed}")]
    Incomplete { needed: u64, actual: u64 },
    #[error("the header is damaged: {0}")]
    Malformed(&'static str),
    #[error("cannot read the file: {0}")]
    Io(io::Error),
}

/// A metadata value. Arrays are not kept: only their element type and length.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    F32(f32),
    F64(f64),
    Bool(bool),
    String(String),
    Array { element: u32, len: u64 },
}

impl Value {
    /// The value as an unsigned number, if it is a non-negative integer.
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::U8(v) => Some(v.into()),
            Value::U16(v) => Some(v.into()),
            Value::U32(v) => Some(v.into()),
            Value::U64(v) => Some(v),
            Value::I8(v) => u64::try_from(v).ok(),
            Value::I16(v) => u64::try_from(v).ok(),
            Value::I32(v) => u64::try_from(v).ok(),
            Value::I64(v) => u64::try_from(v).ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Header {
    pub version: u32,
    pub metadata: Vec<(String, Value)>,
    pub tensor_count: u64,
    /// The number of weights in all tensors.
    pub parameters: u64,
    /// Where tensor data starts, which is also the length of the header.
    pub data_offset: u64,
    /// How many bytes of tensor data the tensor table describes; `None` when a tensor has
    /// a type this reader does not know, so the size cannot be checked.
    pub data_bytes: Option<u64>,
}

impl Header {
    /// Reads a header from the start of `input`, reading no further than the header.
    pub fn read(input: impl Read) -> Result<Self, Error> {
        Parser { input, position: 0 }.header()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.metadata
            .iter()
            .find_map(|(k, v)| (k == key).then_some(v))
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn architecture(&self) -> Option<&str> {
        self.string("general.architecture")
    }

    /// The model's own name, without the file name as a fallback.
    pub fn name(&self) -> Option<&str> {
        ["general.name", "general.basename"]
            .into_iter()
            .find_map(|key| self.string(key).filter(|s| !s.trim().is_empty()))
    }

    pub fn file_type(&self) -> Option<FileType> {
        let raw = self.get("general.file_type")?.as_u64()?;
        FileType::from_raw(u32::try_from(raw).ok()?)
    }

    /// The temperature the model's author recommends, if the file gives one that makes sense.
    pub fn temperature(&self) -> Option<f64> {
        let value = match self.get("general.sampling.temp")? {
            Value::F32(v) => f64::from(*v),
            Value::F64(v) => *v,
            _ => return None,
        };
        (0.0..=2.0).contains(&value).then_some(value)
    }

    /// The longest context the model was trained for, in tokens.
    pub fn context_length(&self) -> Option<u64> {
        let arch = self.architecture()?;
        self.get(&format!("{arch}.context_length"))?.as_u64()
    }

    /// "0.6B", "8B", "135M": the file's own label, or one counted from the tensors.
    pub fn size_label(&self) -> Option<String> {
        if let Some(label) = self.string("general.size_label").filter(|s| !s.is_empty()) {
            return Some(label.to_owned());
        }
        count_label(self.parameters)
    }

    /// What identifies the model's tokenizer: its type, pre-tokenizer, the number of tokens
    /// and merges, and the begin and end token ids. Two models with the same one can share
    /// guesses (ADR 0020). `None` when the type, the tokens or the end token is missing.
    pub fn vocab(&self) -> Option<String> {
        let text = |key: &str| {
            self.string(key)
                .filter(|s| !s.is_empty() && s.len() <= MAX_VOCAB_PART && s.is_ascii())
        };
        let count = |key: &str| match self.get(key) {
            Some(Value::Array { len, .. }) => Some(*len),
            _ => None,
        };
        let id = |key: &str| self.get(key).and_then(Value::as_u64);
        let model = text("tokenizer.ggml.model")?;
        let tokens = count("tokenizer.ggml.tokens").filter(|&n| n > 0)?;
        let eos = id("tokenizer.ggml.eos_token_id")?;
        let or_none = |v: Option<u64>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
        Some(format!(
            "{model}/{}/{tokens}/{}/{}/{eos}",
            text("tokenizer.ggml.pre").unwrap_or("-"),
            or_none(count("tokenizer.ggml.merges")),
            or_none(id("tokenizer.ggml.bos_token_id")),
        ))
    }

    /// Checks that a file of `len` bytes holds all the tensor data the header describes.
    pub fn check_len(&self, len: u64) -> Result<(), Error> {
        let needed = self
            .data_offset
            .checked_add(self.data_bytes.unwrap_or(0))
            .ok_or(Error::Malformed("tensor data size overflows"))?;
        if len < needed {
            return Err(Error::Incomplete {
                needed,
                actual: len,
            });
        }
        Ok(())
    }
}

fn count_label(parameters: u64) -> Option<String> {
    let p = parameters as f64;
    Some(if parameters >= 10_000_000_000 {
        format!("{:.0}B", p / 1e9)
    } else if parameters >= 100_000_000 {
        trim_zero(&format!("{:.1}B", p / 1e9))
    } else if parameters >= 1_000_000 {
        format!("{:.0}M", p / 1e6)
    } else {
        return None;
    })
}

fn trim_zero(label: &str) -> String {
    label.replace(".0B", "B")
}

struct Parser<R> {
    input: R,
    position: u64,
}

impl<R: Read> Parser<R> {
    fn header(mut self) -> Result<Header, Error> {
        if self.bytes::<4>()? != *b"GGUF" {
            return Err(Error::NotGguf);
        }
        let version = self.u32()?;
        // Version 1 used 32-bit counts and is no longer written or read by llama.cpp.
        if !(2..=3).contains(&version) {
            return Err(Error::UnsupportedVersion(version));
        }
        let tensor_count = self.u64()?;
        let key_count = self.u64()?;
        if key_count > MAX_KEYS {
            return Err(Error::Malformed("too many metadata keys"));
        }
        if tensor_count > MAX_TENSORS {
            return Err(Error::Malformed("too many tensors"));
        }

        let mut metadata = Vec::new();
        for _ in 0..key_count {
            let key = self.string(MAX_KEY_LEN)?;
            let kind = self.u32()?;
            let value = self.value(kind)?;
            if metadata.iter().any(|(k, _)| *k == key) {
                return Err(Error::Malformed("a metadata key appears twice"));
            }
            metadata.push((key, value));
        }

        let alignment = match metadata.iter().find(|(k, _)| k == "general.alignment") {
            None => DEFAULT_ALIGNMENT,
            Some((_, Value::U32(a))) if a.is_power_of_two() && *a <= MAX_ALIGNMENT => *a,
            Some(_) => return Err(Error::Malformed("general.alignment is not a power of two")),
        };

        let mut parameters: u64 = 0;
        let mut data_bytes = Some(0u64);
        for _ in 0..tensor_count {
            let _name = self.string(MAX_TENSOR_NAME_LEN)?;
            let dims = self.u32()?;
            if dims == 0 || dims > MAX_DIMS {
                return Err(Error::Malformed(
                    "a tensor has an impossible number of dimensions",
                ));
            }
            let mut shape = [1u64; MAX_DIMS as usize];
            for d in shape.iter_mut().take(dims as usize) {
                *d = self.u64()?;
            }
            let ggml_type = self.u32()?;
            let offset = self.u64()?;
            if !offset.is_multiple_of(u64::from(alignment)) {
                return Err(Error::Malformed("a tensor is not aligned"));
            }
            let elements = shape
                .iter()
                .try_fold(1u64, |n, &d| n.checked_mul(d))
                .ok_or(Error::Malformed("a tensor is impossibly large"))?;
            parameters = parameters
                .checked_add(elements)
                .ok_or(Error::Malformed("the model is impossibly large"))?;
            data_bytes = match (data_bytes, types::tensor_bytes(ggml_type, &shape)) {
                (Some(total), Some(bytes)) => {
                    let bytes = bytes?;
                    let end = offset
                        .checked_add(bytes)
                        .ok_or(Error::Malformed("a tensor is impossibly large"))?;
                    Some(total.max(end))
                }
                _ => None,
            };
        }

        let data_offset = self.position.next_multiple_of(u64::from(alignment));
        if data_offset > MAX_HEADER_BYTES {
            return Err(Error::HeaderTooLarge);
        }
        Ok(Header {
            version,
            metadata,
            tensor_count,
            parameters,
            data_offset,
            data_bytes,
        })
    }

    fn value(&mut self, kind: u32) -> Result<Value, Error> {
        Ok(match kind {
            0 => Value::U8(self.u8()?),
            1 => Value::I8(self.u8()? as i8),
            2 => Value::U16(u16::from_le_bytes(self.bytes()?)),
            3 => Value::I16(i16::from_le_bytes(self.bytes()?)),
            4 => Value::U32(self.u32()?),
            5 => Value::I32(i32::from_le_bytes(self.bytes()?)),
            6 => Value::F32(f32::from_le_bytes(self.bytes()?)),
            7 => match self.u8()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Error::Malformed("a boolean is neither 0 nor 1")),
            },
            8 => Value::String(self.string(MAX_HEADER_BYTES)?),
            9 => {
                let element = self.u32()?;
                let len = self.u64()?;
                self.skip_array(element, len)?;
                Value::Array { element, len }
            }
            10 => Value::U64(self.u64()?),
            11 => Value::I64(i64::from_le_bytes(self.bytes()?)),
            12 => Value::F64(f64::from_le_bytes(self.bytes()?)),
            _ => return Err(Error::Malformed("unknown metadata type")),
        })
    }

    fn skip_array(&mut self, element: u32, len: u64) -> Result<(), Error> {
        let fixed: u64 = match element {
            0 | 1 | 7 => 1,
            2 | 3 => 2,
            4..=6 => 4,
            10..=12 => 8,
            8 => {
                for _ in 0..len {
                    let n = self.u64()?;
                    self.skip(n)?;
                }
                return Ok(());
            }
            9 => return Err(Error::Malformed("nested arrays are not supported")),
            _ => return Err(Error::Malformed("unknown metadata type")),
        };
        let n = len.checked_mul(fixed).ok_or(Error::HeaderTooLarge)?;
        self.skip(n)
    }

    fn string(&mut self, max: u64) -> Result<String, Error> {
        let len = self.u64()?;
        if len > max {
            return Err(Error::Malformed("a string is too long"));
        }
        self.claim(len)?;
        // `len` now fits in what is left of the header limit, so it is safe to allocate.
        let mut buf = vec![0; len as usize];
        self.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|_| Error::Malformed("a string is not UTF-8"))
    }

    /// Reserves `n` bytes of the header limit before they are read or skipped.
    fn claim(&self, n: u64) -> Result<(), Error> {
        match self.position.checked_add(n) {
            Some(end) if end <= MAX_HEADER_BYTES => Ok(()),
            _ => Err(Error::HeaderTooLarge),
        }
    }

    fn skip(&mut self, n: u64) -> Result<(), Error> {
        self.claim(n)?;
        let copied = io::copy(&mut (&mut self.input).take(n), &mut io::sink()).map_err(io_error)?;
        if copied < n {
            return Err(Error::EndsInHeader);
        }
        self.position += n;
        Ok(())
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), Error> {
        self.claim(buf.len() as u64)?;
        self.input.read_exact(buf).map_err(io_error)?;
        self.position += buf.len() as u64;
        Ok(())
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut buf = [0; N];
        self.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.bytes::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }
}

fn io_error(error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        Error::EndsInHeader
    } else {
        Error::Io(error)
    }
}

#[cfg(test)]
mod tests;
