//! FAKE-08 814991a audio (jtothebell and contributors, MIT), including
//! Zepto-8 playback, synth and filters (Sam Hocevar, 2016–2024, WTFPL 2).
//! See NOTICE-FAKE-08. The host drains one block every other 60 Hz frame.
mod channel;
mod noise;
mod synth;
#[cfg(test)]
mod tests;

use channel::Channel;
use retroflux_dsp::floor_pcm;
use synth::Noise;

const RATE: f64 = 22050.0;
const TICKS_PER_SECOND: f64 = RATE / 183.0;

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(from = "SavedAudio")]
pub(crate) struct Audio {
    music: Music,
    channels: [Channel; 4],
    tracks: [Channel; 4],
    noise: Noise,
    startup: bool,
    #[serde(default)]
    queued_pcm: u16,
    // Temporary pair sums, overwritten before every use. Not device state.
    #[serde(skip)]
    pairs: PairSums,
}

#[derive(Clone)]
struct PairSums(Vec<[i32; 2]>);

impl Default for PairSums {
    fn default() -> Self {
        // Reserve the larger paced callback before any sound starts.
        Self(vec![[0; 2]; 2196])
    }
}

impl PairSums {
    fn cleared(&mut self, len: usize) -> &mut [[i32; 2]] {
        // Mixer probes can render longer spans than either host clock.
        if len > self.0.len() {
            self.0.resize(len, [0; 2]);
        }
        let pairs = &mut self.0[..len];
        pairs.fill([0; 2]);
        pairs
    }
}

#[derive(serde::Deserialize)]
struct SavedAudio {
    music: Music,
    channels: [Channel; 4],
    tracks: Option<[Channel; 4]>,
    noise: Noise,
    #[serde(default)]
    startup: bool,
    #[serde(default)]
    queued_pcm: u16,
}

impl From<SavedAudio> for Audio {
    fn from(mut saved: SavedAudio) -> Self {
        // Older P8T2 states used one bank, suspending music during an SFX.
        let tracks = saved.tracks.unwrap_or_else(|| {
            saved.channels.each_mut().map(|ch| {
                if ch.music {
                    std::mem::take(ch)
                } else {
                    let mut track = Channel::default();
                    track.pending = ch.pending.take();
                    track
                }
            })
        });
        Self {
            music: saved.music,
            channels: saved.channels,
            tracks,
            noise: saved.noise,
            startup: saved.startup,
            queued_pcm: saved.queued_pcm,
            pairs: PairSums::default(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Music {
    pattern: i32,
    count: i16,
    reserved: u8,
    #[serde(with = "clock")]
    tick: f64,
    duration: f64,
    gain: f32,
    slope: f32,
}

// Decimal save formats can round f64 by one ulp, which changes the sample
// at which a cursor crosses a note boundary. Preserve the clock bits.
mod clock {
    pub fn serialize<S: serde::Serializer>(value: &f64, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_u64(value.to_bits())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(input: D) -> Result<f64, D::Error> {
        let value = f64::from_bits(serde::Deserialize::deserialize(input)?);
        if !value.is_finite() {
            return Err(serde::de::Error::custom("invalid audio clock"));
        }
        Ok(value)
    }
}

impl Default for Music {
    fn default() -> Self {
        Self {
            pattern: -1,
            count: -1,
            reserved: 0,
            tick: -1.0,
            duration: 0.0,
            gain: 0.0,
            slope: 0.0,
        }
    }
}

// Both music and effects read from live RAM, including mid-note edits.
struct Sound<'a>(&'a [u8]);

impl<'a> Sound<'a> {
    fn read(ram: &'a [u8], id: u8) -> Self {
        let start = 0x3200 + usize::from(id & 63) * 68;
        Self(&ram[start..start + 68])
    }

    fn speed(&self) -> u8 {
        self.0[65]
    }

    fn looping(&self) -> bool {
        self.0[66] < self.0[67]
    }

    fn wrap(&self, pos: f64) -> f64 {
        let start = f64::from(self.0[66]);
        let end = f64::from(self.0[67]);
        if end > start && pos >= end {
            (pos - start) % (end - start) + start
        } else {
            pos
        }
    }

    fn cutoff(&self) -> Option<u8> {
        (self.0[67] == 0 && self.0[66] != 0).then_some(self.0[66])
    }
}

fn pattern(ram: &[u8], id: i32) -> &[u8] {
    let start = 0x3100 + (id as usize & 63) * 4;
    &ram[start..start + 4]
}

fn duration(ram: &[u8], tracks: &[u8]) -> f64 {
    // The first non-looping track sets the duration; otherwise the slowest loop wins.
    let mut ticks = 0;
    for &track in tracks.iter().filter(|&&track| track & 64 == 0) {
        let sound = Sound::read(ram, track);
        let speed = u16::from(sound.speed());
        if !sound.looping() {
            if speed > 0 {
                ticks = speed * u16::from(sound.cutoff().unwrap_or(32).min(32));
            }
            break;
        }
        ticks = ticks.max(speed * 32);
    }
    if ticks == 0 { 32.0 } else { f64::from(ticks) }
}

// In-phase sweeps show separate music and SFX buses. Each limits
// channel pairs, then their sum, before a final shared limiter.
fn compress(sample: i32) -> i32 {
    let dry = sample.clamp(-24576, 24576);
    dry + (sample - dry) / 5
}

fn bus([a, b, c, d]: [i32; 4]) -> i32 {
    mix_pairs([a + b, c + d])
}

// Each voice already fits i16, including deliberately wrapped distortion.
// Compressing two such values maps [-65536, 65534] back into i16, so Q0
// saturation is exact at the pair, bus and final output boundaries.
fn mix_pairs([first, second]: [i32; 2]) -> i32 {
    compress(compress(first) + compress(second))
}

impl Audio {
    // The 0.2.7 -x player reports cumulative queued bytes across flips.
    // This models queue status, not the separate serial PCM output path.
    pub fn queue_pcm(&mut self, bytes: u16) {
        self.queued_pcm = self.queued_pcm.wrapping_add(bytes);
    }

    pub fn queued_pcm(&self) -> u16 {
        self.queued_pcm
    }

    pub(crate) fn desktop_start(&mut self) {
        // The first render selects the host clock, including after restore.
        self.startup = true;
        for ch in self.channels.iter_mut().chain(&mut self.tracks) {
            ch.delay = Some(0);
        }
    }

    pub(crate) fn call(&mut self, ram: &[u8], name: &str, args: &[i32]) -> Option<Vec<i32>> {
        let arg = |i: usize, fallback| args.get(i).map_or(fallback, |x| x >> 16);
        let id = arg(0, 0);
        let value = match name {
            "sfx" => self.sfx(ram, id, arg(1, -1), arg(2, 0), arg(3, -1)),
            "music" => {
                let ms = arg(1, 0) as f32;
                if id == -1 {
                    if ms > 0.0 && self.music.gain > 0.0 {
                        self.music.slope = -self.music.gain * (1000.0 / ms);
                    } else {
                        // Release reservations and stat() IDs synchronously.
                        // The voices still decay at their current gain.
                        self.start_pattern(ram, -1);
                    }
                } else if (0..64).contains(&id) {
                    self.music.count = 0;
                    self.music.reserved = arg(2, 0) as u8 & 15;
                    (self.music.gain, self.music.slope) = if ms > 0.0 {
                        (0.0, 1000.0 / ms)
                    } else {
                        (1.0, 0.0)
                    };
                    self.start_pattern(ram, id);
                }
                return Some(vec![]);
            }
            "stat" => self.stat(id)?,
            _ => return None,
        };
        Some(vec![value << 16])
    }

    fn active(&self, i: usize) -> &Channel {
        if self.channels[i].main.id.is_some() {
            &self.channels[i]
        } else {
            &self.tracks[i]
        }
    }

    fn stat(&self, code: i32) -> Option<i32> {
        let code = match code {
            46..=56 => code - 30,
            _ => code,
        };
        Some(match code {
            16..=19 => self
                .active((code - 16) as usize)
                .main
                .id
                .map_or(-1, i32::from),
            20..=23 => {
                let cursor = &self.active((code - 20) as usize).main;
                cursor.id.map_or(-1, |_| cursor.position as i32)
            }
            24 => self.music.pattern,
            25 => i32::from(self.music.count),
            26 => self.music.tick as i32,
            _ => return None,
        })
    }

    fn sfx(&mut self, ram: &[u8], id: i32, channel: i32, offset: i32, length: i32) -> i32 {
        if !(-2..64).contains(&id) || !(-2..4).contains(&channel) || offset > 31 {
            return 0;
        }
        if channel == -2 || id < 0 {
            for (i, ch) in self.channels.iter_mut().enumerate() {
                if channel == -2 {
                    if ch.main.id == Some(id as u8) {
                        ch.main.id = None;
                    }
                } else if channel == -1 || channel == i as i32 {
                    if id == -2 {
                        ch.release = true;
                    } else {
                        ch.main.id = None;
                    }
                }
            }
            return 0;
        }
        let id = id as u8;
        let index = if channel == -1 {
            let Some(index) = self.select(ram, id) else {
                return 0;
            };
            index
        } else {
            channel as usize
        };
        for ch in &mut self.channels {
            if ch.main.id == Some(id) {
                ch.main.id = None;
            }
        }
        let ch = &mut self.channels[index];
        ch.launch(id, offset.max(0) as f64, length.max(0) as f64, false);
        index as i32
    }

    fn select(&self, ram: &[u8], id: u8) -> Option<usize> {
        let free = (0..4).filter(|i| self.music.reserved & (1 << i) == 0);
        // Prefer vacant/repeated channels, then music. Steal the fastest
        // effect as a last resort, breaking ties in favour of higher indices.
        free.min_by_key(|&i| {
            let ch = self.active(i);
            match ch.main.id {
                None => (0, 0, 0),
                Some(n) if n == id => (0, 0, 0),
                Some(_) if ch.music => (1, 0, 0),
                Some(n) => (2, Sound::read(ram, n).speed(), 3 - i),
            }
        })
    }

    fn start_pattern(&mut self, ram: &[u8], id: i32) {
        for ch in &mut self.tracks {
            ch.pending = None;
            ch.main.id = None;
        }
        if !(0..64).contains(&id) {
            self.music = Music {
                gain: self.music.gain,
                slope: self.music.slope,
                ..Music::default()
            };
            return;
        }
        let tracks = pattern(ram, id);
        self.music.pattern = id;
        self.music.tick = 0.0;
        self.music.duration = duration(ram, tracks);
        for (ch, &track) in self.tracks.iter_mut().zip(tracks) {
            if track & 64 != 0 {
                continue;
            }
            ch.launch(track & 63, 0.0, 0.0, true);
        }
    }

    // Advance before guest commands: a fade started on the step that earns
    // a callback has not elapsed yet. A 10 ms fade one step earlier is full.
    pub(crate) fn advance_fade(&mut self, ram: &[u8]) {
        let m = &mut self.music;
        if m.pattern < 0 || m.slope == 0.0 || ram[0x5f2f] == 1 {
            return;
        }
        let next = m.gain + m.slope / 60.0;
        if next <= 0.0 {
            // Release at the outgoing voice's level rather than muting its tail.
            self.start_pattern(ram, -1);
        } else {
            m.gain = next.min(1.0);
        }
    }

    fn advance_music(&mut self, ram: &[u8], dt: f64) {
        let m = &mut self.music;
        if m.slope == f32::MIN {
            // Older checkpoints deferred immediate stops until rendering.
            self.start_pattern(ram, -1);
            return;
        }
        let step = TICKS_PER_SECOND * dt;
        let before = m.tick;
        m.tick += step;
        if (m.tick - m.tick.round()).abs() < 1e-8 {
            m.tick = m.tick.round();
        }
        // The official player emits the entire final tick before switching.
        if before < m.duration {
            return;
        }
        let tracks = pattern(ram, m.pattern);
        let mut next = m.pattern + 1;
        if tracks[2] & 128 != 0 {
            next = -1;
        } else if tracks[1] & 128 != 0 {
            next = m.pattern;
            while next > 0 && pattern(ram, next)[0] & 128 == 0 {
                next -= 1;
            }
        }
        m.count = m.count.wrapping_add(1);
        self.start_pattern(ram, next);
        if self.music.pattern >= 0 {
            self.music.tick = step;
        }
    }

    #[cfg(test)]
    pub(crate) fn render(&mut self, ram: &[u8]) -> [[i16; 2]; 735] {
        let mut block = [[0; 2]; 735];
        self.render_standard(ram, &mut block);
        block
    }

    pub(crate) fn render_standard(&mut self, ram: &[u8], block: &mut [[i16; 2]; 735]) {
        // The asynchronous desktop driver leaves channel 0 at this phase.
        // The paced driver (render_into directly) starts it at zero, even
        // after idle callbacks. Buffer length alone doesn't select the phase.
        if self.startup {
            self.channels[0].start_at(26056);
        }
        self.render_into(ram, block);
    }

    pub(crate) fn render_into(&mut self, ram: &[u8], block: &mut [[i16; 2]]) {
        #[cfg(feature = "profile")]
        crate::profile::Counter::Samples.add(block.len() as u64);
        self.startup = false;
        let paused = ram[0x5f2f] == 1;
        let controls = std::array::from_fn::<_, 4, _>(|i| channel::Controls::read(ram, i));
        // Render SFX first: a voice still occupied at the end of this
        // callback masks its music track for the whole callback. The
        // muted oscillator and its release still advance.
        let idle = std::array::from_fn::<_, 4, _>(|i| self.channels[i].begin_idle(paused));
        for (ch, &silent) in self.channels.iter_mut().zip(&idle) {
            if silent {
                ch.skip_idle(block.len());
            }
        }
        let sfx = !idle.iter().all(|&silent| silent);
        if sfx {
            // Noise draws are shared. Each effect consumes its entire
            // callback before the next channel, not one tick at a time.
            let pairs = self.pairs.cleared(block.len());
            for (i, ch) in self.channels.iter_mut().enumerate() {
                if !idle[i] {
                    #[cfg(feature = "profile")]
                    crate::profile::Counter::Effects.add(block.len() as u64);
                    for sums in &mut *pairs {
                        sums[i / 2] +=
                            ch.sample(ram, &controls[i], &self.music, &mut self.noise, paused);
                    }
                }
            }
            for (output, &sums) in block.iter_mut().zip(pairs.iter()) {
                *output = [floor_pcm::<0>(mix_pairs(sums)); 2];
            }
        } else {
            block.fill([0; 2]);
        }
        let masked = self.channels.each_ref().map(|ch| ch.main.id.is_some());
        let sequencing = !paused && (0..64).contains(&self.music.pattern);
        if sequencing {
            self.advance_music(ram, controls[0].dt);
        }
        let mut idle = std::array::from_fn::<_, 4, _>(|i| self.tracks[i].begin_idle(paused));
        if sequencing || !idle.iter().all(|&x| x) {
            for (sample, output) in block.iter_mut().enumerate() {
                if sample != 0 && sequencing && (0..64).contains(&self.music.pattern) {
                    self.advance_music(ram, controls[0].dt);
                }
                let mut samples = [0; 4];
                for (i, ch) in self.tracks.iter_mut().enumerate() {
                    if idle[i] {
                        // A new pattern can launch an idle track mid-block.
                        if !sequencing || ch.main.id.is_none() {
                            continue;
                        }
                        ch.skip_idle(sample);
                        idle[i] = false;
                    }
                    #[cfg(feature = "profile")]
                    crate::profile::Counter::Tracks.add(1);
                    let pcm = ch.sample(ram, &controls[i], &self.music, &mut self.noise, paused);
                    if !masked[i] {
                        samples[i] = pcm;
                    }
                }
                *output = [floor_pcm::<0>(compress(i32::from(output[0]) + bus(samples))); 2];
            }
        } else if sfx {
            for output in block.iter_mut() {
                *output = [floor_pcm::<0>(compress(i32::from(output[0]))); 2];
            }
        }
        for (ch, idle) in self.tracks.iter_mut().zip(idle) {
            if idle {
                ch.skip_idle(block.len());
            }
        }
    }
}
