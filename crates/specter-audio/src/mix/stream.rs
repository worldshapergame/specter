//! Same primary, image, edge, modal, and late responses as the clip
//! reader. The dry PCM is an absolute-time ring, not a decoded asset.
use super::*;
#[derive(Clone, Copy, Default)]
pub(super) struct Running {
    id: u64,
    taps: [Tap; PATHS],
    low: [f32; 2],
    mid: [f32; 2],
}
impl Running {
    pub(super) fn render(
        &mut self,
        source: &Live,
        tick: u64,
        out: &mut [[f32; 2]],
        elapsed: f32,
        settle: f32,
    ) {
        let Some(pcm) = live::read(source.slot, source.id) else {
            return;
        };
        if self.id != source.id {
            *self = Self { id: source.id, ..Default::default() };
        }
        let mut work = [[[0.; 3]; 2]; BLOCK];
        let work = &mut work[..out.len()];
        let r = &source.primary;
        let frames = out.len() as f32;
        for (i, p) in r.paths[..r.count].iter().enumerate() {
            // The original client already emits the identity path at the
            // listener. Never duplicate that direct packet on our endpoint.
            if source.original && i == 0 {
                continue;
            }
            let tap = &mut self.taps[i];
            let (end, itd, gain) = tap.prepare(p, r, elapsed, frames, RATE, settle);
            for e in 0..2 {
                let side = 0.5 - e as f32;
                let old = (tap.delay + side * tap.itd).max(0.);
                let new = (end + side * itd).max(0.);
                let advance = 1. - (new - old) / frames;
                let mut g = tap.gain[e];
                let dg = mul(sub(gain[e], g), 1. / frames);
                let mut offset = -old;
                for o in &mut *work {
                    let a = offset.floor();
                    let k = tick as i64 + a as i64;
                    let x = pcm.at(k)[e];
                    let y = pcm.at(k + 1)[e];
                    let mut sample = x + (y - x) * (offset - a);
                    if i == 0 && r.mode[0] != 0. {
                        sample += resonance(&mut tap.ear[e].ring, r.mode, sample);
                    }
                    o[e] = add(o[e], mul(g, sample));
                    g = add(g, dg);
                    offset += advance;
                }
            }
            tap.delay = end;
            tap.itd = itd;
            tap.gain = gain;
        }
        if let Some(response) = &source.late {
            response.live(&pcm, tick, work);
        }
        // LP(lo)*g0 + (LP(mid)-LP(lo))*g1 + (x-LP(mid))*g2
        for (sample, channels) in out.iter_mut().zip(work.iter()) {
            for e in 0..2 {
                let [a, b, c] = channels[e];
                self.low[e] += 0.0448 * (a - b - self.low[e]);
                self.mid[e] += 0.325 * (b - c - self.mid[e]);
                sample[e] += c + self.low[e] + self.mid[e];
            }
        }
    }
}
