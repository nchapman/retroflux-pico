//! Oscillators and output effects. Explicit fused operations match the
//! arm64 reference's rounding in interpolation.

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Noise(u32, pub super::noise::Stream);

impl Default for Noise {
    fn default() -> Self {
        Self(1, super::noise::Stream::default())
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
    #[serde(default)]
    pub secondary: u16,
    #[serde(default)]
    delta: u16,
    #[serde(default)]
    pub console_noise: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    noise_level: Option<i32>,
    noise_phase: f32,
    noise_value: f32,
}

impl Voice {
    #[inline]
    pub fn silent(&self) -> Self {
        // After a rest, restart the primary oscillator and its noise
        // clock together. A fading tail keeps its own copy of both.
        let restart = self.frequency == 0.0;
        Self {
            phase: if restart { 0.0 } else { self.phase },
            noise_phase: if restart { 0.0 } else { self.noise_phase },
            noise_value: self.noise_value,
            // Releasing the oscillator does not disconnect the delay line.
            // Keep the selected echo tap until the next note sets its sends.
            filters: (self.filters / 24 % 3) * 24,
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
            self.delta = delta;
            self.secondary = if self.console_noise {
                self.secondary
            } else if matches!(self.instrument, 3 | 5) && self.detune() != 0 {
                let step = u32::from(delta) * 255 / 256;
                self.secondary
                    .wrapping_add((step * u32::from(self.detune())) as u16)
            } else if self.instrument == 7 {
                self.secondary
                    .wrapping_add((u32::from(delta) * 127 / 128) as u16)
            } else {
                (self.phase * 65536.0) as u16
            };
        } else {
            self.phase += step as f32;
        }
    }

    #[inline]
    pub fn noise_tick(&mut self) {
        // A following phaser hears the start of the last noise tick.
        self.secondary = (self.phase * 65536.0) as u16;
    }

    pub fn delta(&self) -> u16 {
        self.delta
    }

    fn detune(&self) -> u8 {
        self.filters / 8 % 3
    }

    pub fn plain(&self) -> bool {
        (matches!(self.instrument, 3 | 5) || self.filters.is_multiple_of(24))
            && !self.custom
            && (matches!(self.instrument, 0..=5 | 7) || self.console_noise)
    }

    // The oscillator uses eight fractional bits per volume step. The
    // mixer converts this to 384 units per step, truncating a second time.
    pub fn volume_256(&self) -> i32 {
        (self.volume * 1792.0 + 0.0002) as i32
    }

    // A noise tick keeps the mixer level it started with, including its
    // outgoing 64 samples. Impulses still use the unscaled note volume.
    pub fn latch_music_gain(&mut self, music: &super::Music) {
        if !self.music {
            return;
        }
        // A release inherits the last rendered level, not a gain reached
        // between callbacks. Don't apply the live gain again on output.
        self.music = false;
        if music.gain < 1.0 {
            if self.plain() {
                let gain = (music.gain * 256.0) as i32;
                let volume = self.volume_256() * gain / 256;
                if self.console_noise {
                    self.noise_level = Some(volume * 3 / 2);
                } else {
                    self.volume = volume as f32 / 1792.0;
                }
            } else {
                self.volume *= music.gain;
            }
        }
    }

    pub fn mixer_level(&self) -> i32 {
        self.noise_level
            .unwrap_or_else(|| self.volume_256() * 3 / 2)
    }

    // Integer periodic waves measured in the 0.2.7 mixer. Preserve
    // truncation at the oscillator, gain and volume stages separately.
    fn plain_sample(&self, gain: f32) -> f32 {
        let p = (self.phase * 65536.0) as i32;
        let triangle = |phase: i32| (16384 - (phase - 32768).abs()) * 3 / 4;
        let organ = |phase: i32| {
            if phase < 32768 {
                8192 - (phase - 16384).abs()
            } else {
                (16384 - (phase - 49152).abs()) * 2 / 3 - 8192
            }
        };
        let sample = match self.instrument {
            0 => triangle(p),
            // Tilted triangle peaks seven eighths of the way through.
            1 => p.min((65535 - p) * 7) * 24572 / 57344 - 12286,
            2 => (p - 32768) / 4,
            3 | 4 => {
                let edge = match (self.instrument, self.filters & 4 != 0) {
                    (3, true) => 38912,
                    (3, false) => 32768,
                    _ => 45056,
                };
                if p < edge { -6143 } else { 6143 }
            }
            5 => organ(p),
            7 => triangle(p) + triangle(i32::from(self.secondary)) / 2,
            _ => unreachable!(),
        };
        // Fractional levels first truncate to 8 fractional bits, then
        // to the mixer's 384 units per volume step.
        let detuned = self.detune() != 0;
        let secondary = i32::from(self.secondary);
        let mixed = match self.instrument {
            7 => sample,
            // Buzz replaces the organ's companion with a quiet square.
            5 if self.filters & 4 != 0 => sample + if secondary < 32768 { -1535 } else { 1535 },
            5 if detuned => sample + organ(secondary) / 2,
            3 if detuned => {
                let edge = if self.filters & 4 != 0 { 38912 } else { 32768 };
                sample + if secondary < edge { -3071 } else { 3071 }
            }
            _ => sample * 3 / 2,
        };
        let level = if detuned {
            self.volume_256() * 5 / 4 * 3 / 2
        } else {
            self.mixer_level()
        };
        let level = i64::from(level);
        // Divide only after multiplication. Rounding the gain to f32
        // first can lose one PCM unit even for an exact integer product.
        let pcm = (i64::from(mixed) * level / (384 * 8)) as f32 / 32768.0;
        if self.music { pcm * gain } else { pcm }
    }

    pub fn changed(&self, old: &Self) -> bool {
        if self.console_noise && old.console_noise {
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

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub(super) struct Effects {
    #[serde(deserialize_with = "read_delay")]
    delay: Vec<f32>,
    cursor: usize,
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
        }
    }
}

impl Effects {
    pub fn settled(&self) -> bool {
        self.delay.iter().all(|&x| x == 0.0)
    }

    pub fn skip(&mut self, samples: usize) {
        self.cursor = (self.cursor % 732 + samples) % 732;
    }

    #[inline]
    pub fn echo(&self, mut signal: f32, sends: [f32; 4]) -> f32 {
        if sends[0] == 0.0 && sends[1] == 0.0 {
            return signal;
        }
        // Both echo taps store the same wet signal, so share a delay line.
        let i = self.cursor % 732;
        signal += sends[0] * self.delay[(i + 366) % 732] * 0.5;
        signal += sends[1] * self.delay[i] * 0.5;
        (signal * 32768.0).trunc() / 32768.0
    }

    #[inline]
    pub fn damp(&mut self, mut signal: f32, sends: [f32; 4]) -> f32 {
        let i = self.cursor % 732;
        // Echo feeds back the damped output. Both the echo sum and the
        // one-pole smoother truncate toward zero at PCM precision.
        let previous = self.delay[(i + 731) % 732];
        if sends[2] != 0.0 || sends[3] != 0.0 {
            let divisor = if sends[3] != 0.0 { 4.0 } else { 2.0 };
            let dry = (signal * 32768.0).trunc();
            signal = ((dry + previous * 32768.0 * (divisor - 1.0)) / divisor).trunc() / 32768.0;
        }
        self.delay[i] = (signal * 32768.0).trunc() / 32768.0;
        self.cursor = (i + 1) % 732;
        signal
    }
}
