//! Little-endian interleaved PCM, common to files and render buffers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Format {
    pub channels: usize,
    pub rate: usize,
    pub width: usize,
    pub float: bool,
}
impl Format {
    pub fn parse(b: &[u8]) -> Option<Self> {
        let u16_at = |i| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
        let mut tag = u16_at(0)?;
        if tag == 0xfffe {
            // KSDATAFORMAT_SUBTYPE_PCM / IEEE_FLOAT. Do not treat an encoded
            // passthrough payload as PCM just because its container is 16-bit.
            if u16_at(16)? < 22
                || b.get(26..40)? != [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]
            {
                return None;
            }
            tag = u16_at(24)?;
        }
        let channels = u16_at(2)?;
        let rate = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
        let bits = u16_at(14)?;
        if !matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32 | 64))
            || !(1..=32).contains(&channels)
            || !(8000..=384000).contains(&rate)
            || u16_at(12)? != channels * (bits / 8)
        {
            return None;
        }
        Some(Self { channels, rate, width: bits / 8, float: tag == 3 })
    }
    pub fn stride(self) -> usize {
        self.channels * self.width
    }
    #[inline]
    pub fn read(self, b: &[u8]) -> f32 {
        match (self.float, self.width) {
            (false, 1) => (b[0] as f32 - 128.) / 128.,
            (false, 2) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.,
            (false, 3) => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.,
            (false, 4) => i32::from_le_bytes(b[..4].try_into().unwrap()) as f32 / 2147483648.,
            (true, 4) => f32::from_le_bytes(b[..4].try_into().unwrap()),
            (true, 8) => f64::from_le_bytes(b[..8].try_into().unwrap()) as f32,
            _ => 0.,
        }
    }
    #[cfg(windows)]
    #[inline]
    pub fn write(self, b: &mut [u8], x: f32) {
        match (self.float, self.width) {
            (false, 1) => b[0] = (x * 128. + 128.).round() as u8,
            (false, 2) => b[..2].copy_from_slice(&((x * 32768.).round() as i16).to_le_bytes()),
            (false, 3) => b[..3].copy_from_slice(
                &((x * 8388608.).round().clamp(-8388608., 8388607.) as i32).to_le_bytes()[..3],
            ),
            (false, 4) => b[..4].copy_from_slice(&((x * 2147483648.).round() as i32).to_le_bytes()),
            (true, 4) => b[..4].copy_from_slice(&x.to_le_bytes()),
            (true, 8) => b[..8].copy_from_slice(&(x as f64).to_le_bytes()),
            _ => (),
        }
    }
}
