//! The files a map carries inside itself: a zip with stored or LZMA-packed entries.

use crate::bytes::{Bytes, Result, fail};
use std::collections::HashMap;

/// No single file in a map is larger than this; a larger claim is a broken or hostile map.
pub const MOST: usize = 512 << 20;

/// Keep compressed entries packed until a scene actually asks for one.
/// A map may bundle gigabytes of unrelated models, sounds and animation.
pub struct Entry {
    data: Vec<u8>,
    unpacked: Option<usize>,
}

impl Entry {
    #[cfg(windows)]
    pub(crate) fn audio_size(&self) -> usize {
        self.unpacked.unwrap_or(self.data.len())
    }

    pub fn read(&self) -> Option<Vec<u8>> {
        match self.unpacked {
            None => Some(self.data.clone()),
            Some(size) => unpack(&self.data[4..9], &self.data[9..], size).ok(),
        }
    }
}

pub fn read(bytes: Bytes) -> Result<HashMap<String, Entry>> {
    // The list of files is found from the end
    let end = (0..=bytes.0.len().saturating_sub(22))
        .rev()
        .take(66_000)
        .find(|&at| bytes.u32(at) == Ok(0x0605_4B50));
    let Some(end) = end else { return fail("the map's own files have no list") };
    let count = bytes.u16(end + 10)?;
    let mut at = bytes.u32(end + 16)? as usize;
    let mut files = HashMap::new();
    for _ in 0..count {
        if bytes.u32(at)? != 0x0201_4B50 {
            return fail("the list of the map's own files is broken");
        }
        let method = bytes.u16(at + 10)?;
        let packed = bytes.u32(at + 20)? as usize;
        let size = bytes.u32(at + 24)? as usize;
        let name_length = bytes.u16(at + 28)? as usize;
        let skip = bytes.u16(at + 30)? as usize + bytes.u16(at + 32)? as usize;
        let local = bytes.u32(at + 42)? as usize;
        let name = String::from_utf8_lossy(bytes.slice(at + 46, name_length)?.0)
            .to_ascii_lowercase()
            .replace('\\', "/");
        at += 46 + name_length + skip;

        let begin = local + 30 + bytes.u16(local + 26)? as usize + bytes.u16(local + 28)? as usize;
        let data = bytes.slice(begin, packed)?;
        let unpacked = match method {
            0 if packed <= MOST => None,
            14 if packed >= 9 && size <= MOST => Some(size),
            _ => continue,
        };
        files.insert(name, Entry { data: data.0.to_vec(), unpacked });
    }
    Ok(files)
}

/// Unpacks raw LZMA data of a known size.
pub fn unpack(properties: &[u8], data: &[u8], size: usize) -> Result<Vec<u8>> {
    if size > MOST {
        return fail("a packed part claims to be too large");
    }
    let mut whole = Vec::with_capacity(13 + data.len());
    whole.extend_from_slice(properties);
    whole.extend_from_slice(&(size as u64).to_le_bytes());
    whole.extend_from_slice(data);
    let mut out = Vec::with_capacity(size);
    match lzma_rs::lzma_decompress(&mut whole.as_slice(), &mut out) {
        Ok(()) => Ok(out),
        Err(error) => fail(format!("LZMA: {error:?}")),
    }
}
