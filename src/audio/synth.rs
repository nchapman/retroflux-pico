//! Oscillators and output effects. Explicit fused operations match the
//! arm64 reference's rounding in interpolation and filter feedback.

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Noise(u32, #[cfg(feature = "pico8-027")] pub super::noise::Stream);

impl Default for Noise {
    fn default() -> Self {
        Self(
            1,
            #[cfg(feature = "pico8-027")]
            super::noise::Stream::default(),
        )
    }
}

impl Noise {
    // Darwin libc's default rand() stream, local to this machine and
    // independent of guest srand(), also used by fading voices.
    fn next(&mut self) -> f32 {
        self.0 = (u64::from(self.0) * 16807 % 2147483647) as u32;
        (self.0 as f32 / i32::MAX as f32) * 2.0 - 1.0
    }
}

pub(super) fn blend(a: f32, b: f32, t: f32) -> f32 {
    (b - a).mul_add(t, a)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Voice {
    pub instrument: u8,
    pub custom: bool,
    pub key: u8,
    pub filters: u8,
    pub frequency: f32,
    pub volume: f32,
    pub music: bool,
    pub phase: f32,
    // The second oscillator survives rests even when the primary restarts.
    #[cfg(feature = "pico8-027")]
    #[serde(default)]
    secondary: u16,
    #[cfg(feature = "pico8-027")]
    #[serde(default)]
    delta: u16,
    #[cfg(feature = "pico8-027")]
    #[serde(default)]
    pub console_noise: bool,
    noise_phase: f32,
    noise_value: f32,
}

impl Voice {
    #[cfg(feature = "pico8-027")]
    pub fn start_at(&mut self, phase: u16) {
        self.phase = f32::from(phase) / 65536.0;
        self.secondary = phase;
    }

    #[inline]
    pub fn silent(&self) -> Self {
        // After a rest, restart the primary oscillator and its noise
        // clock together. A fading tail keeps its own copy of both.
        let restart = cfg!(feature = "pico8-027") && self.frequency == 0.0;
        Self {
            phase: if restart { 0.0 } else { self.phase },
            noise_phase: if restart { 0.0 } else { self.noise_phase },
            noise_value: self.noise_value,
            #[cfg(feature = "pico8-027")]
            secondary: self.secondary,
            ..Self::default()
        }
    }

    #[inline]
    pub fn advance(&mut self, dt: f64) {
        let step = f64::from(self.frequency) * dt;
        if self.plain() {
            self.noise_phase = 0.0;
            // A 440 Hz square advances 1307/65536 turns, not 1308.
            // Undo f32 Hz conversion error before truncating fractional steps.
            let delta = (step * 65536.0 + 0.0005) as u16;
            self.phase = (self.phase + f32::from(delta) / 65536.0).fract();
            #[cfg(feature = "pico8-027")]
            {
                self.delta = delta;
                self.secondary = if self.console_noise {
                    self.secondary
                } else if self.instrument == 7 {
                    self.secondary
                        .wrapping_add((u32::from(delta) * 127 / 128) as u16)
                } else {
                    (self.phase * 65536.0) as u16
                };
            }
        } else {
            self.phase += step as f32;
        }
    }

    #[inline]
    #[cfg(feature = "pico8-027")]
    pub fn noise_tick(&mut self) {
        // A following phaser hears the start of the last noise tick.
        self.secondary = (self.phase * 65536.0) as u16;
    }

    #[cfg(feature = "pico8-027")]
    pub fn delta(&self) -> u16 {
        self.delta
    }

    pub fn console_noise(&self) -> bool {
        #[cfg(feature = "pico8-027")]
        {
            self.console_noise
        }
        #[cfg(not(feature = "pico8-027"))]
        {
            false
        }
    }

    pub fn plain(&self) -> bool {
        cfg!(feature = "pico8-027")
            && self.filters == 0
            && !self.custom
            && (matches!(self.instrument, 0..=5 | 7) || self.console_noise())
    }

    // Unfiltered periodic waves measured in the 0.2.7 mixer. Preserve
    // truncation at the oscillator, gain and volume stages separately.
    fn plain_sample(&self, gain: f32) -> f32 {
        let p = (self.phase * 65536.0) as i32;
        let triangle = |phase: i32| (16384 - (phase - 32768).abs()) * 3 / 4;
        let sample = match self.instrument {
            0 => triangle(p),
            // Tilted triangle peaks seven eighths of the way through.
            1 => p.min((65535 - p) * 7) * 24572 / 57344 - 12286,
            2 => (p - 32768) / 4,
            3 | 4 => {
                let edge = if self.instrument == 3 { 32768 } else { 45056 };
                if p < edge { -6143 } else { 6143 }
            }
            5 if p < 32768 => 8192 - (p - 16384).abs(),
            5 => (16384 - (p - 49152).abs()) * 2 / 3 - 8192,
            #[cfg(feature = "pico8-027")]
            7 => triangle(p) + triangle(i32::from(self.secondary)) / 2,
            _ => unreachable!(),
        };
        // Fractional levels first truncate to 8 fractional bits, then
        // to the mixer's 384 units per volume step.
        let level = ((self.volume * 1792.0 + 0.0002) as i32 * 3 / 2) as f32 / 384.0;
        let mixed = if self.instrument == 7 {
            sample
        } else {
            sample * 3 / 2
        };
        let pcm = (mixed as f32 * level / 8.0).trunc() / 32768.0;
        if self.music { pcm * gain } else { pcm }
    }

    pub fn changed(&self, old: &Self) -> bool {
        if self.console_noise() && old.console_noise() {
            return false;
        }
        if self.plain() && old.plain() {
            return self.instrument != old.instrument
                || self.volume != old.volume
                || self.frequency != old.frequency;
        }
        self.instrument != old.instrument
            || (self.volume - old.volume).abs() > 0.1
            || (self.frequency - old.frequency).abs() > 0.01 * self.frequency.min(old.frequency)
    }

    pub fn output(&mut self, noise: &mut Noise, gain: f32) -> f32 {
        if self.plain() {
            return self.plain_sample(gain);
        }
        let mut signal = self.wave(noise);
        let detune = self.filters / 8 % 3;
        if detune != 0 && self.instrument != 6 {
            let ratio = match (self.instrument, detune) {
                (0, 1) => 0.75,
                (0, _) => 1.5,
                (7, 1) => 49.0 / 50.0,
                (_, 1) => 200.0 / 199.0,
                (5, _) => 800.0 / 199.0,
                _ => 400.0 / 199.0,
            };
            let mut extra = self.clone();
            extra.phase *= ratio;
            if self.instrument == 5 && detune == 2 {
                extra.instrument = 0;
            }
            signal += extra.wave(noise) * 0.5;
        }
        let level = self.volume * if self.music { gain * 0.5 } else { 0.5 };
        (signal * level).clamp(-1.0, 1.0)
    }

    fn wave(&mut self, noise: &mut Noise) -> f32 {
        let p = self.phase;
        let t = p.fract();
        let buzz = self.filters & 4 != 0;
        let tilted = |peak: f32| {
            if t < peak {
                2.0 * t / peak - 1.0
            } else {
                2.0 * (1.0 - t) / (1.0 - peak) - 1.0
            }
        };
        let saw = if t < 0.5 { t } else { t - 1.0 };
        match self.instrument {
            0 => {
                let tri = 1.0 - (4.0 * t - 2.0).abs();
                if buzz {
                    tri.mul_add(0.75, tilted(0.875) * 0.25) * 0.5
                } else {
                    tri * 0.5
                }
            }
            1 => tilted(if buzz { 0.975 } else { 0.875 }) * 0.5,
            2 if !buzz => 0.653 * saw,
            2 => {
                let bias = if (p % 2.0 - 1.0).abs() < 0.5 {
                    0.085
                } else {
                    0.0
                };
                0.653 * saw.mul_add(0.83, -bias)
            }
            3 | 4 => {
                let duty = match (self.instrument, buzz) {
                    (3, false) => 0.5,
                    (3, true) => 0.4,
                    (_, false) => 0.316,
                    (_, true) => 0.255,
                };
                if t < duty { 0.25 } else { -0.25 }
            }
            5 => {
                let mut organ = if t < 0.5 {
                    3.0 - t.mul_add(24.0, -6.0).abs()
                } else {
                    1.0 - (16.0 * t - 12.0).abs()
                };
                if buzz {
                    if t < 0.5 {
                        organ = organ * 2.0 + 3.0;
                    }
                    organ = if t < 0.5 && organ > -1.875 {
                        organ.mul_add(0.2, -1.0)
                    } else {
                        organ + 0.5
                    };
                }
                organ / 9.0
            }
            6 => {
                let weight = (p - self.noise_phase) * 8.858923;
                self.noise_phase = p;
                self.noise_value = weight.mul_add(noise.next(), self.noise_value) / (1.0 + weight);
                let low = 1.0 - f32::from(self.key) / 63.0;
                let hiss = self.noise_value * 1.5 * low.mul_add(low, 1.0);
                if self.filters & 2 != 0 {
                    hiss * (2.0 * saw)
                } else {
                    hiss
                }
            }
            7 => {
                let mut phaser = 2.0 - (8.0 * t - 4.0).abs();
                phaser += 1.0 - (4.0 * (p * 109.0 / 110.0).fract() - 2.0).abs();
                if buzz {
                    phaser += 0.25 - ((p * 2.0 + 0.5).fract() - 0.5).abs();
                    phaser += 0.125 - (0.5 * (p * 4.0).fract() - 0.25).abs();
                }
                phaser / 6.0
            }
            _ => 0.0,
        }
    }

    #[inline]
    pub fn sends(&self) -> [f32; 4] {
        let echo = self.filters / 24 % 3;
        let damp = self.filters / 72 % 3;
        [echo == 1, echo == 2, damp == 1, damp == 2].map(f32::from)
    }
}

// W3C Audio EQ Cookbook high shelves, slope 1 at 22050 Hz. Precomputed
// normalized [b0,b1,b2,a1,a2] for 2400 Hz / -6 dB and 1000 Hz / -12 dB.
const SHELVES: [[f32; 5]; 2] = [
    [0.5886186, -0.54388475, 0.1923361, -1.2031661, 0.44023615],
    [0.28899577, -0.4174869, 0.16424046, -1.7153312, 0.7510804],
];

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
struct Filter {
    inputs: [f32; 2],
    outputs: [f32; 2],
}

impl Filter {
    #[inline]
    fn apply(&mut self, x: f32, [b0, b1, b2, a1, a2]: [f32; 5]) -> f32 {
        let [x1, x2] = self.inputs;
        let [y1, y2] = self.outputs;
        let feed = b2.mul_add(x2, b0.mul_add(x, b1 * x1));
        let y = (-a2).mul_add(y2, (-a1).mul_add(y1, feed));
        self.inputs = [x, x1];
        self.outputs = [y, y1];
        y
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Effects {
    #[serde(deserialize_with = "read_delay")]
    delay: Vec<f32>,
    cursor: usize,
    filters: [Filter; 2],
}

fn read_delay<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<f32>, D::Error> {
    let samples: Vec<f32> = serde::Deserialize::deserialize(input)?;
    if samples.len() != 732 {
        return Err(serde::de::Error::custom("invalid audio delay length"));
    }
    Ok(samples)
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            delay: vec![0.0; 732],
            cursor: 0,
            filters: Default::default(),
        }
    }
}

impl Effects {
    // A quiet filter may retain a nonzero subnormal indefinitely. Only skip
    // if one silent step leaves both histories bit-identical and emits zero PCM.
    pub fn settled(&self, forced: [bool; 4]) -> bool {
        let mut signal = 0.0;
        for (n, filter) in self.filters.iter().enumerate() {
            let mut next = filter.clone();
            let wet = next.apply(signal, SHELVES[n]);
            if next.inputs.map(f32::to_bits) != filter.inputs.map(f32::to_bits)
                || next.outputs.map(f32::to_bits) != filter.outputs.map(f32::to_bits)
            {
                return false;
            }
            signal = blend(signal, wet, f32::from(forced[n + 2]));
        }
        signal.abs() < f32::MIN_POSITIVE && self.delay.iter().all(|x| x.to_bits() == 0)
    }

    pub fn skip(&mut self, samples: usize) {
        self.cursor = (self.cursor % 732 + samples) % 732;
    }

    #[inline]
    pub fn process(&mut self, mut signal: f32, sends: [f32; 4]) -> f32 {
        // Both echo taps store the same wet signal, so share a delay line.
        let i = self.cursor % 732;
        signal += sends[0] * self.delay[(i + 366) % 732] * 0.5;
        signal += sends[1] * self.delay[i] * 0.5;
        self.delay[i] = signal;
        self.cursor = (i + 1) % 732;
        for (n, filter) in self.filters.iter_mut().enumerate() {
            let wet = filter.apply(signal, SHELVES[n]);
            signal = blend(signal, wet, sends[n + 2]);
        }
        signal
    }
}
