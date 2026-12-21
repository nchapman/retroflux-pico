use std::{cell::OnceCell, sync::LazyLock};

use super::{
    Music, RATE, Sound,
    synth::{Effects, Noise, Voice, blend},
};

pub(super) struct Controls {
    pub dt: f64,
    octave_down: bool,
    forced: [bool; 4],
    distort: u8,
    // Controls live for one render block, during which sound RAM is immutable.
    ends: [OnceCell<u8>; 64],
}

impl Controls {
    pub fn read(ram: &[u8], index: usize) -> Self {
        let bit = 1 << index;
        let high = bit << 4;
        let [rate, echo, clip, damp] = [ram[0x5f40], ram[0x5f41], ram[0x5f42], ram[0x5f43]];
        Self {
            dt: if rate & bit != 0 { 0.5 } else { 1.0 } / RATE,
            octave_down: rate & high != 0,
            forced: [
                echo & high != 0,
                echo & bit != 0,
                damp & high != 0,
                damp & bit != 0,
            ],
            distort: (clip >> index) & 0x11,
            ends: [const { OnceCell::new() }; 64],
        }
    }

    fn audible_end(&self, id: u8, sound: &Sound<'_>) -> u8 {
        *self.ends[usize::from(id & 63)].get_or_init(|| {
            (0..32)
                .rfind(|n| sound.0[n * 2 + 1] & 14 != 0)
                .map_or(0, |n| (n + 1) as u8)
        })
    }

    #[inline]
    fn pcm(&self, signal: f32) -> i32 {
        let scale = if cfg!(feature = "pico8-027") {
            32768.0
        } else {
            32767.99
        };
        let x = (signal.clamp(-0.99, 0.99) * scale) as i32;
        let quantized = match self.distort {
            0 => return x,
            0x10 if x < 0 => x - 4096,
            _ => x,
        };
        i32::from((quantized / 4096 * 0x1249) as i16)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Cursor {
    pub id: Option<u8>,
    #[serde(with = "super::clock")]
    pub position: f64,
    #[serde(with = "super::clock")]
    elapsed: f64,
    prev_key: u8,
    prev_volume: f32,
}

#[inline]
fn hz(key: u8) -> f32 {
    // A restored cursor's previous key can span the full byte range.
    static HZ: LazyLock<[f32; 256]> =
        LazyLock::new(|| std::array::from_fn(|key| 440.0 * ((key as f32 - 33.0) / 12.0).exp2()));
    HZ[usize::from(key)]
}

fn pitch(key: u8, plain: bool) -> f32 {
    if plain {
        console_pitch(f32::from(key))
    } else {
        hz(key)
    }
}

// Single-note saw sweeps and slides place interpolation *before* the
// phase-step truncation and octave shift. The final entry bridges B to C.
fn console_pitch(note: f32) -> f32 {
    const OCTAVE: [u16; 13] = [
        523, 554, 587, 622, 659, 698, 740, 784, 831, 880, 932, 984, 1046,
    ];
    let key = note as usize;
    let i = key % 12;
    let hz = blend(f32::from(OCTAVE[i]), f32::from(OCTAVE[i + 1]), note.fract());
    let step = (f64::from(hz) * 65536.0 / RATE) as u32;
    let delta = (step << (key / 12)) >> 3;
    delta as f32 * (RATE as f32 / 65536.0)
}

struct Playback {
    pitch: f32,
    #[cfg(feature = "pico8-027")]
    child: bool,
    length: f64,
    music: bool,
    release: bool,
}

impl Cursor {
    fn note(
        &mut self,
        sound: &Sound<'_>,
        voice: &mut Voice,
        control: &Controls,
        play: &Playback,
        pos: f64,
        rate: f64,
    ) {
        let speed = sound.speed().max(1);
        let n = pos as usize;
        let lo = sound.0[n * 2];
        let hi = sound.0[n * 2 + 1];
        let key = lo & 63;
        let volume = f32::from(hi >> 1 & 7) / 7.0;
        let effect = hi >> 4 & 7;
        // Header bit 0 is inaudible on all eight unfiltered instruments.
        let filters = if cfg!(feature = "pico8-027") {
            sound.0[64] & !1
        } else {
            sound.0[64]
        };
        let slide_out = cfg!(feature = "pico8-027")
            && effect == 1
            && self.prev_volume > 0.0
            && hi & 128 == 0
            && filters == 0;
        if volume > 0.0 || slide_out {
            voice.key = key;
            voice.volume = volume;
            voice.instrument = lo >> 6 | (hi & 1) << 2;
            voice.custom = hi & 128 != 0;
            voice.filters = filters;
            voice.music = play.music;
            #[cfg(feature = "pico8-027")]
            {
                voice.console_noise =
                    voice.instrument == 6 && !voice.custom && voice.filters == 0 && !play.child;
            }
            let plain = voice.plain();
            voice.frequency = pitch(key, plain) * play.pitch;
            let ticks = (pos * f64::from(speed) + 1e-7) as usize;
            let t = if plain {
                (ticks % usize::from(speed)) as f32 / f32::from(speed)
            } else {
                pos.fract() as f32
            };
            match effect {
                1 if plain => {
                    // Interpolate semitones first, then adjacent table entries.
                    let note = blend(f32::from(self.prev_key & 63), f32::from(key), t);
                    voice.frequency = console_pitch(note) * play.pitch;
                    voice.volume = blend(self.prev_volume, volume, t);
                }
                1 => {
                    voice.frequency = blend(hz(self.prev_key), voice.frequency, t);
                    if self.prev_volume > 0.0 {
                        voice.volume = blend(self.prev_volume, volume, t);
                    }
                }
                2 if plain => {
                    let depth = [0, 1, 2, 1, 0, -1, -2, -1][ticks / 2 % 8];
                    voice.frequency *= 1.0 + depth as f32 / 128.0;
                }
                2 => {
                    let wobble = ((7.5 * pos / rate).fract() - 0.5).abs() - 0.25;
                    voice.frequency =
                        blend(voice.frequency, voice.frequency * 1.0594631, wobble as f32);
                }
                3 => voice.frequency *= 1.0 - t,
                4 => voice.volume *= t,
                5 => voice.volume *= 1.0 - t,
                fx @ (6 | 7) => {
                    let multiplier = (if speed <= 8 { 8 } else { 4 }) >> (fx - 6);
                    let sub = if plain {
                        (ticks / (16 / multiplier)) & 3
                    } else {
                        (f64::from(multiplier as u8) * 7.5 * pos / rate) as usize & 3
                    };
                    voice.frequency = pitch(sound.0[((n & !3) + sub) * 2] & 63, plain);
                }
                _ => {}
            }
            if control.octave_down {
                voice.frequency *= 0.5;
            }
            #[cfg(feature = "pico8-027")]
            if voice.console_noise() {
                let tick = pos * f64::from(speed);
                if (tick - tick.round()).abs() < 1e-7 {
                    voice.noise_tick();
                }
            }
            if plain && voice.volume == 0.0 {
                *voice = voice.silent();
            } else {
                voice.advance(control.dt);
            }
        }
        if n != self.position as usize {
            self.prev_key = key;
            self.prev_volume = volume;
        }
    }

    #[inline(always)]
    fn advance(&mut self, ram: &[u8], voice: &mut Voice, control: &Controls, play: Playback) {
        let Some(id) = self.id else {
            return;
        };
        let sound = Sound::read(ram, id);
        let speed = sound.speed().max(1);
        // The speed byte has only 255 effective rates, even with live RAM edits.
        const RATES: [f64; 256] = {
            let mut rates = [0.0; 256];
            let mut n = 1;
            while n < rates.len() {
                rates[n] = RATE / (183.0 * n as f64);
                n += 1;
            }
            rates
        };
        let rate = RATES[usize::from(speed)];
        let step = rate * control.dt;
        let pos = self.position;
        self.position += step;
        self.elapsed += step;
        // Integer sample counts per note can land just below a boundary
        // after repeated additions (e.g. 3 notes at speed 8 = 4392 samples).
        if cfg!(feature = "pico8-027") {
            for n in [&mut self.position, &mut self.elapsed] {
                if (*n - n.round()).abs() < 1e-9 {
                    *n = n.round();
                }
            }
        }
        if !play.release {
            self.position = sound.wrap(self.position);
        }
        if pos < 32.0 {
            self.note(&sound, voice, control, &play, pos, rate);
        }
        // Length counts elapsed notes, not the absolute position after
        // an offset or wrap. Music does not trim trailing silent notes.
        let mut end = if play.length > 0.0 { play.length } else { 32.0 };
        let mut bounded = play.length > 0.0 || !sound.looping();
        if !play.music {
            if let Some(stop) = sound.cutoff() {
                end = end.min(f64::from(stop));
                bounded = true;
            }
            if !sound.looping() {
                end = end.min(f64::from(control.audible_end(id, &sound)));
            }
        }
        if bounded && self.elapsed >= end {
            self.id = None;
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Channel {
    pub main: Cursor,
    pub music: bool,
    pub pending: Option<u8>,
    pub release: bool,
    length: f64,
    custom: Cursor,
    previous: (u8, u8),
    voice: Voice,
    tail: Voice,
    fade: f32,
    effects: Effects,
    #[cfg(feature = "pico8-027")]
    #[serde(default)]
    noise_buffer: super::noise::Buffer,
    #[cfg(feature = "pico8-027")]
    #[serde(default)]
    pub idle_phase: Option<u16>,
}

impl Channel {
    pub fn launch(&mut self, id: u8, position: f64, length: f64, music: bool) {
        self.main = Cursor {
            id: Some(id),
            position: position.max(0.0),
            prev_key: 24,
            ..Cursor::default()
        };
        self.length = length;
        self.music = music;
        self.release = false;
        self.previous = (255, 255);
    }

    fn resume(&mut self, ram: &[u8], tick: f64) {
        let Some(id) = self.pending.take() else {
            return;
        };
        let sound = Sound::read(ram, id);
        let mut pos = tick / f64::from(sound.speed().max(1));
        if sound.looping() && !self.release {
            pos = sound.wrap(pos);
        } else if pos > 32.0 {
            return;
        }
        self.launch(id, f64::from(pos as f32), 0.0, true);
    }

    #[inline]
    fn play(&mut self, ram: &[u8], control: &Controls, voice: &mut Voice) -> bool {
        #[cfg(feature = "pico8-027")]
        if self.main.id.is_some()
            && let Some(phase) = self.idle_phase.take()
            && !self.music
        {
            voice.start_at(phase);
        }
        let before = self.main.position;
        let play = Playback {
            pitch: 1.0,
            #[cfg(feature = "pico8-027")]
            child: false,
            length: self.length,
            music: self.music,
            release: self.release,
        };
        self.main.advance(ram, voice, control, play);
        let note = (voice.instrument, voice.key);
        let changed = self.previous != note;
        self.previous = note;
        if voice.volume <= 0.0 {
            return false;
        }
        if !voice.custom {
            return true;
        }
        let after = self.main.position;
        if changed
            || after < before
            || (self.custom.id.is_none() && before.floor() != after.floor())
        {
            self.custom.id = Some(voice.instrument);
            self.custom.position = 0.0;
            self.custom.elapsed = 0.0;
        }
        // Custom instruments use a second cursor, never recurse. Replace
        // the parent oscillator's phase advance with the child's.
        voice.phase = self.voice.phase;
        let gain = voice.volume;
        let child = Playback {
            pitch: voice.frequency / hz(24),
            #[cfg(feature = "pico8-027")]
            child: true,
            length: 0.0,
            music: false,
            release: false,
        };
        self.custom.advance(ram, voice, control, child);
        voice.volume *= gain;
        // A silent child can still clock the noise generator.
        true
    }

    pub fn begin_idle(&mut self, control: &Controls, paused: bool) -> bool {
        if !paused && (self.main.id.is_some() || self.pending.is_some()) {
            return false;
        }
        let silent = self.voice.silent();
        if self.fade > 0.0 || silent.changed(&self.voice) || !self.effects.settled(control.forced) {
            return false;
        }
        // The first silent sample clears note metadata but retains oscillator
        // and noise phase. Pausing bypasses play(), including its note update.
        self.voice = silent;
        if !paused {
            self.previous = (0, 0);
        }
        true
    }

    pub fn skip_idle(&mut self, samples: usize) {
        self.effects.skip(samples);
    }

    #[cfg(feature = "pico8-027")]
    fn noise_sample(
        &mut self,
        ram: &[u8],
        control: &Controls,
        noise: &mut Noise,
        voice: &Voice,
        gain: f32,
    ) -> f32 {
        if !self.voice.console_noise() {
            let phase = ((voice.phase * 65536.0) as u16).wrapping_sub(voice.delta());
            self.noise_buffer.start(&mut noise.1, voice, phase);
        } else if self.noise_buffer.empty() {
            // A tick starts one sample before its first nonzero attack gain.
            // Preview the next note without advancing the visible cursor.
            let mut following = voice.silent();
            self.main.clone().advance(
                ram,
                &mut following,
                control,
                Playback {
                    pitch: 1.0,
                    child: false,
                    length: self.length,
                    music: self.music,
                    release: self.release,
                },
            );
            self.noise_buffer.boundary(&mut noise.1, voice, &following);
        }
        self.noise_buffer.output(voice.music, gain)
    }

    pub fn sample(
        &mut self,
        ram: &[u8],
        control: &Controls,
        music: &Music,
        noise: &mut Noise,
        paused: bool,
    ) -> i32 {
        let mut next = self.voice.silent();
        let mut signal = 0.0;
        if !paused {
            if self.main.id.is_none() {
                self.resume(ram, music.tick);
            }
            if self.play(ram, control, &mut next) {
                #[cfg(feature = "pico8-027")]
                if next.console_noise() {
                    signal = self.noise_sample(ram, control, noise, &next, music.gain);
                }
                if !next.console_noise() {
                    signal = next.output(noise, music.gain);
                }
            }
        }
        if next.changed(&self.voice) {
            if self.fade <= 0.0 {
                self.tail = self.voice.clone();
            }
            self.fade = 1.0;
            next.phase = next.phase.fract();
        }
        self.voice = next;
        let mut sends = self.voice.sends();
        if self.fade > 0.0 {
            let plain = self.voice.plain() && self.tail.plain();
            if plain {
                self.fade -= 1.0 / 64.0;
            }
            self.tail.advance(control.dt);
            #[cfg(feature = "pico8-027")]
            if plain && self.fade == 0.0 && self.main.id.is_none() && !self.tail.music {
                // A completed SFX leaves the oscillator at the end of
                // its release. A rest inside an active SFX does not.
                self.idle_phase = Some((self.tail.phase * 65536.0) as u16);
            }
            let outgoing = if self.tail.console_noise() {
                #[cfg(feature = "pico8-027")]
                {
                    self.noise_buffer.output(self.tail.music, music.gain)
                }
                #[cfg(not(feature = "pico8-027"))]
                {
                    unreachable!()
                }
            } else {
                self.tail.output(noise, music.gain)
            };
            signal = blend(signal, outgoing, self.fade);
            for (send, old) in sends.iter_mut().zip(self.tail.sends()) {
                *send = blend(*send, old, self.fade);
            }
            if !plain {
                self.fade -= (130.0 * control.dt) as f32;
            }
        }
        for (send, forced) in sends.iter_mut().zip(control.forced) {
            if forced {
                *send = 1.0;
            }
        }
        let filtered = self.effects.process(signal, sends);
        if control.distort == 0
            && (self.voice.console_noise() || (self.fade > 0.0 && self.tail.console_noise()))
        {
            // The noise voice has already narrowed to signed PCM. Leave
            // its full range intact for the pair compressor.
            return (filtered * 32768.0) as i16 as i32;
        }
        control.pcm(filtered)
    }
}
