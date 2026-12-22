//! Decode short positional assets. Unclaimed audio stays in the game's
//! render stream, including its original pitch, seek and looping behaviour.
use crate::pcm::Format;
use symphonia::core::{
    audio::SampleBuffer, errors::Error, formats::FormatOptions, io::MediaSourceStream, probe::Hint,
};

pub struct Clip {
    pub samples: Box<[f32]>,
    pub right: Option<Box<[f32]>>,
    pub rate: f32,
    pub power: f32,
    pub repeat: Option<usize>,
}
fn dword(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
const MAX_FRAMES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Wave<'a> {
    fmt: &'a [u8],
    data: &'a [u8],
    cue: Option<usize>,
    end: Option<usize>,
}
impl<'a> Wave<'a> {
    fn layout(&self) -> Option<(Format, usize)> {
        let f = Format::parse(self.fmt)?;
        let n = self.data.len() / f.stride();
        let end = self.end.unwrap_or(n);
        if f.channels > 2
            || end < 2
            || end > n
            || self.cue.is_some_and(|p| p + 1 >= end)
            || n > MAX_FRAMES.min(f.rate * 30)
            || self.data.len() % f.stride() != 0
        {
            return None;
        }
        Some((f, n))
    }

    fn pcm(&self) -> Option<(usize, bool)> {
        let (fmt, n) = self.layout()?;
        // Integer PCM is always finite and bounded. Floating samples and
        // compressed packets require validation before taking ownership.
        (!fmt.float).then_some((n * fmt.channels * 4, self.cue.is_some()))
    }

    fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
            return None;
        }
        let mut wav = Self::default();
        let mut at = 12;
        let limit = dword(bytes, 4)?.checked_add(8)?;
        let bytes = bytes.get(..limit)?;
        while at + 8 <= limit {
            let size = dword(bytes, at + 4)?;
            let chunk = bytes.get(at + 8..at.checked_add(8 + size)?)?;
            match &bytes[at..at + 4] {
                b"fmt " => wav.fmt = chunk,
                b"data" => wav.data = chunk,
                b"cue " if wav.end.is_none() && dword(chunk, 0)? > 0 => wav.cue = dword(chunk, 24),
                b"smpl" if dword(chunk, 28)? > 0 => {
                    // Only indefinite forward loops can be represented exactly.
                    if dword(chunk, 40)? != 0 || dword(chunk, 56)? != 0 {
                        return None;
                    }
                    wav.cue = Some(dword(chunk, 44)?);
                    wav.end = Some(dword(chunk, 48)?.checked_add(1)?);
                }
                _ => {}
            }
            at += 8 + size + (size & 1);
        }
        Some(wav)
    }
}
impl Clip {
    pub fn bytes(&self) -> usize {
        self.samples.len() * if self.right.is_some() { 8 } else { 4 }
    }
    fn finish(
        mut left: Vec<f32>,
        mut right: Vec<f32>,
        rate: usize,
        cue: Option<usize>,
        end: Option<usize>,
    ) -> Option<Self> {
        if let Some(n) = end {
            if n > left.len() {
                return None;
            }
            left.truncate(n);
            right.truncate(n);
        }
        if left.len() < 2
            || left.len() > MAX_FRAMES
            || left.len() > rate * 30
            || cue.is_some_and(|p| p + 1 >= left.len())
        {
            return None;
        }
        let mut energy = 0.;
        for &x in left.iter().chain(&right) {
            if !x.is_finite() || x.abs() > 4. {
                return None;
            }
            energy += x * x;
        }
        let power = energy / (left.len() + right.len()) as f32;
        Some(Clip {
            samples: left.into_boxed_slice(),
            right: (!right.is_empty()).then(|| right.into_boxed_slice()),
            rate: rate as f32,
            power,
            repeat: cue,
        })
    }
    pub fn wav(bytes: &[u8]) -> Option<Self> {
        let wave = Wave::parse(bytes)?;
        let (f, n) = wave.layout()?;
        let mut left = Vec::with_capacity(n);
        let mut right = Vec::with_capacity(if f.channels == 2 { n } else { 0 });
        if f.channels == 1 && f.width == 2 {
            left.extend(
                wave.data.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.),
            );
        } else {
            for frame in wave.data.chunks_exact(f.stride()) {
                left.push(f.read(frame));
                if f.channels == 2 {
                    right.push(f.read(&frame[f.width..]));
                }
            }
        }
        Self::finish(left, right, f.rate, wave.cue, wave.end)
    }

    /// The decoder thread owns the encoded data. Never claim a partial decode.
    pub fn decode(bytes: Vec<u8>) -> Option<Self> {
        if let Some(clip) = Self::wav(&bytes) {
            return Some(clip);
        }
        let (cue, end) = if bytes.starts_with(b"RIFF") {
            let w = Wave::parse(&bytes)?;
            // Invalid or out-of-budget PCM should not be retried by another decoder.
            if Format::parse(w.fmt).is_some() {
                return None;
            }
            (w.cue, w.end)
        } else {
            (None, None)
        };
        let stream =
            MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
        let opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let mut reader = symphonia::default::get_probe()
            .format(&Hint::new(), stream, &opts, &Default::default())
            .ok()?
            .format;
        let track = reader.default_track()?;
        let id = track.id;
        let mut decoder =
            symphonia::default::get_codecs().make(&track.codec_params, &Default::default()).ok()?;
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut layout = None;
        loop {
            let packet = match reader.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                _ => return None,
            };
            if packet.track_id() != id {
                continue;
            }
            let pcm = decoder.decode(&packet).ok()?;
            let spec = *pcm.spec();
            let channels = spec.channels.count();
            let rate = spec.rate as usize;
            if !(1..=2).contains(&channels)
                || !(8000..=384000).contains(&rate)
                || *layout.get_or_insert((channels, rate)) != (channels, rate)
                || pcm.capacity() > MAX_FRAMES
                || left.len() + pcm.frames() > MAX_FRAMES.min(rate * 30)
            {
                return None;
            }
            let mut buf = SampleBuffer::<f32>::new(pcm.frames() as u64, spec);
            buf.copy_interleaved_ref(pcm);
            for frame in buf.samples().chunks_exact(channels) {
                left.push(frame[0]);
                if channels == 2 {
                    right.push(frame[1]);
                }
            }
        }
        Self::finish(left, right, layout?.1, cue, end)
    }
}

pub(crate) fn pcm_layout(bytes: &[u8]) -> Option<(usize, bool)> {
    Wave::parse(bytes)?.pcm()
}
