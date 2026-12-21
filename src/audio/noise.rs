//! Unfiltered 0.2.7 noise inferred from sustained, single-channel WAVs.
//! The stream is independent of guest srand(). Render a whole tick before
//! its outgoing voice: interleaving their draws changes both waveforms.
use super::synth::Voice;
use std::collections::VecDeque;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Stream(u32, u32);

impl Default for Stream {
    fn default() -> Self {
        // Effective state before the first draw, fitted across pitches.
        Self(0x80cc_8aab, 0xa691_a3a8)
    }
}

impl Stream {
    fn centered(&mut self, radius: u32) -> i32 {
        self.1 = self.1.rotate_left(16).wrapping_add(self.0);
        self.0 = self.0.wrapping_add(self.1);
        (self.1 % (2 * radius)) as i32 - radius as i32
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default)]
struct Walk {
    level: i32,
    phase: u16,
    hold: bool,
}

impl Walk {
    fn sample(&mut self, stream: &mut Stream, voice: &Voice) -> i32 {
        let step = u32::from(voice.delta());
        self.level = self.level.clamp(-6143, 6143);
        // A key-zero drop at speed 194 sweeps one phase unit per tick.
        // Below 79 the walk narrows by 30 per step. Below 50 only the
        // phase-triggered impulses consume random draws.
        if !self.hold && step >= 50 {
            let radius = if step < 79 {
                (step - 50) * 30 + 6
            } else {
                (step + 140) * 4
            };
            self.level += stream.centered(radius);
        }
        self.hold = !self.hold;
        // Rare extra draws on either half of the pair. Grouping exceptions
        // by phase (rather than time) reveals a quadratic, modulo 8192.
        let p = u32::from(self.phase & 8191) + 209;
        if ((p * p + 8192 - 3472) & 8191) * 3 < step + 498 {
            // Impulses feed back into the walk before mixer quantization.
            self.level += stream.centered(6143) * voice.volume_256() / (7 * 256);
        }
        self.phase = self.phase.wrapping_add(step as u16);
        // The highest keys attenuate in 1/80 steps. Narrow the voice
        // before crossfading: large bursts wrap, not saturate.
        let gain = match voice.key {
            0..=48 => 80,
            49..=50 => 79,
            51..=52 => 78,
            53..=54 => 77,
            55..=57 => 76,
            58..=59 => 75,
            60..=62 => 74,
            _ => 73,
        };
        i32::from(((self.level >> 6) * voice.mixer_level() * 15 * gain / (384 * 80)) as i16)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Buffer {
    walk: Walk,
    samples: VecDeque<i32>,
}

impl Buffer {
    pub fn empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn start(&mut self, stream: &mut Stream, voice: &Voice, phase: u16) {
        // Restart pitch phase, but keep both the walk level and its half-rate clock.
        self.walk.phase = phase;
        self.samples.clear();
        self.fill(stream, voice);
        // The hidden first sample has zero attack gain, but consumes a draw.
        self.samples.pop_front();
    }

    fn fill(&mut self, stream: &mut Stream, voice: &Voice) {
        self.samples
            .extend((0..183).map(|_| self.walk.sample(stream, voice)));
    }

    pub fn boundary(&mut self, stream: &mut Stream, old: &Voice, next: &Voice, finished: bool) {
        // A rest preserves the main walk. At the end of the sound the
        // release owns the oscillator, just as it owns the final pitch phase.
        let mut tail = self.walk;
        if next.console_noise {
            self.fill(stream, next);
            for (t, pcm) in (0..64).zip(&mut self.samples) {
                let outgoing = tail.sample(stream, old);
                *pcm = (*pcm * t + outgoing * (64 - t)) / 64;
            }
        } else {
            // Keep the raw release for the channel's normal crossfade.
            self.samples
                .extend((0..64).map(|_| tail.sample(stream, old)));
            if finished {
                self.walk = tail;
            }
        }
    }

    pub fn output(&mut self, music: bool, gain: f32) -> f32 {
        let pcm = self.samples.pop_front().unwrap_or_default() as f32 / 32768.0;
        if music { pcm * gain } else { pcm }
    }
}
