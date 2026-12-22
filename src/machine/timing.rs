//! Estimate the 0.2.7 virtual workload separately from the VM safety budget.
use crate::runtime::{Poll, Value};
use serde::{Deserialize, Serialize};

const TICK: u32 = (1 << 23) / 60;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Timing {
    pub pending: u32,
    // Initialization and explicit flips can span a save/restore boundary.
    #[serde(default, skip_serializing_if = "Usage::empty")]
    usage: Usage,
    startup: Option<u32>,
    slow: bool,
    skip: bool,
    recovery: u8,
    first_flip_overrun: Option<bool>,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Usage {
    api: u32,
    boot: u32,
    fast: bool,
}

impl Usage {
    fn empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Timing {
    pub fn charge_api(&mut self, cycles: u32) {
        self.usage.api = self.usage.api.saturating_add(cycles);
    }

    pub fn usage(&self, cycles: u32, api_only: bool) -> Value {
        // The first update reports the full boot cost at the callback rate,
        // even though the draw scheduler only sees its 30 Hz remainder.
        let budget = if self.usage.fast { TICK } else { 2 * TICK };
        let used = if api_only {
            self.usage.api
        } else {
            cycles.saturating_add(self.usage.boot)
        };
        Value::Num(((u64::from(used) << 16) / u64::from(budget)) as i32)
    }

    pub fn extra_ticks(&self, cycles: u32) -> u32 {
        self.startup.unwrap_or_else(|| cycles / (2 * TICK) * 2)
    }

    pub fn poll(&mut self, poll: Poll, cycles: &mut u32) {
        let overrun = *cycles > TICK * if self.slow { 2 } else { 1 };
        match poll {
            Poll::Update30 | Poll::Update60 => {
                // Boot consumes whole 30 Hz intervals before the callback
                // rate is known. The first draw shares the remainder.
                self.first_flip_overrun = None;
                self.slow = self.startup.is_none() || poll == Poll::Update30;
                if self.startup.is_none() {
                    self.usage.boot = *cycles / (2 * TICK) * (2 * TICK);
                    self.startup = Some(self.extra_ticks(*cycles));
                    *cycles %= 2 * TICK;
                } else {
                    self.usage = Usage::default();
                    *cycles = 0;
                }
                self.usage.fast = poll == Poll::Update60;
            }
            Poll::AfterDraw => {
                self.usage = Usage::default();
                // An explicit flip presents the first interval. Only that
                // interval can start recovery; the final draw consumes one
                // recovery slot unless it also runs over budget.
                self.recovery = match self.first_flip_overrun {
                    Some(true) if !overrun => 1,
                    Some(true) => 2,
                    None if overrun => 2,
                    _ => self.recovery.saturating_sub(1),
                };
                self.skip = self.recovery > 0;
            }
            Poll::Flip => {
                self.usage.api = 0;
                self.usage.boot = 0;
                self.first_flip_overrun.get_or_insert(overrun);
                self.startup = Some(self.extra_ticks(*cycles));
                *cycles = 0;
            }
        }
    }
    pub fn frame_rate(&self, target: bool) -> i32 {
        let hz = if self.usage.fast { 60 } else { 30 };
        if !target && self.recovery > 0 {
            hz / 2
        } else {
            hz
        }
    }

    pub fn draw_due(&mut self) -> bool {
        !std::mem::take(&mut self.skip)
    }
}

pub(super) fn api_cost(name: &str, args: &[Value]) -> u32 {
    match name {
        "cls" => 2048,
        "print" => 76 + 2 * args.first().map_or(0, |v| v.bytes_len() as u32),
        "btnp" | "btn" => 10,
        "stat" => 32,
        _ => 0,
    }
}
