//! Little-endian reads that fail instead of going out of bounds. Maps and models come from strangers: nothing in a file
//! is trusted, and nothing in it may stop the game.

use std::fmt;

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn fail<T>(why: impl Into<String>) -> Result<T> {
    Err(Error(why.into()))
}

#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

macro_rules! numbers {
    ($($name:ident: $type:ty),+) => { $(
        pub fn $name(&self, at: usize) -> Result<$type> {
            Ok(<$type>::from_le_bytes(self.array(at)?))
        }
    )+ };
}

impl<'a> Bytes<'a> {
    pub fn array<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        match self.0.get(at..).and_then(|rest| rest.first_chunk()) {
            Some(bytes) => Ok(*bytes),
            None => fail(format!("the file ends before byte {at}")),
        }
    }

    numbers!(u8: u8, u16: u16, i16: i16, u32: u32, i32: i32, f32: f32);

    pub fn vec3(&self, at: usize) -> Result<[f32; 3]> {
        Ok([self.f32(at)?, self.f32(at + 4)?, self.f32(at + 8)?])
    }

    /// A place or a count, which files hold as a signed number.
    pub fn index(&self, at: usize) -> Result<usize> {
        usize::try_from(self.i32(at)?).or_else(|_| fail(format!("a negative place at byte {at}")))
    }

    pub fn slice(&self, at: usize, length: usize) -> Result<Bytes<'a>> {
        match at.checked_add(length).and_then(|end| self.0.get(at..end)) {
            Some(part) => Ok(Bytes(part)),
            None => fail(format!("the file ends inside the {length} bytes at {at}")),
        }
    }

    /// `count` records of `size` bytes each, from `at`.
    pub fn records(
        &self,
        at: usize,
        count: usize,
        size: usize,
    ) -> Result<impl Iterator<Item = Bytes<'a>> + use<'a>> {
        let all = match count.checked_mul(size) {
            Some(length) => self.slice(at, length)?,
            None => return fail("a count too large to be true"),
        };
        Ok(all.0.chunks_exact(size).map(Bytes))
    }

    /// A text that ends with a zero, or with the file.
    pub fn text(&self, at: usize) -> Result<String> {
        match self.0.get(at..) {
            Some(rest) => {
                let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
                Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
            }
            None => fail(format!("a text begins past the file's end, at {at}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stop_at_the_end() {
        let bytes = Bytes(&[1, 0, 0, 0, b'a', b'b', 0]);
        assert_eq!(bytes.u32(0), Ok(1));
        assert_eq!(bytes.text(4).as_deref(), Ok("ab"));
        assert!(bytes.u32(4).is_err());
        assert!(bytes.u32(usize::MAX).is_err());
        assert!(bytes.slice(usize::MAX, 2).is_err());
        assert!(bytes.records(0, usize::MAX, 2).is_err());
    }
}
