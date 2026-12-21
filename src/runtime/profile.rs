//! Per-thread work counts for instrumented SDK replays, never machine state.
//! Dispatch is a fetched VM operation, not a host instruction or a source token.
use super::Op;
use std::cell::Cell;

// Keep the hot path to a single indexed increment. Match exhaustively so a
// new compiler operation cannot silently disappear from the distribution.
macro_rules! counters {
    ($($counter:ident => $label:literal,)* ; $($op:ident),* $(,)?) => {
        pub(crate) enum Counter { $($counter,)* $($op,)* }
        const NAMES: &[&str] = &[$($label,)* $(concat!("dist.cpu.op.", stringify!($op)),)*];

        pub(super) fn dispatch(op: &Op) {
            match op {
                $(Op::$op { .. } => Counter::$op,)*
            }.add(1);
        }
    };
}

counters! {
    Dispatch => "cpu.dispatch",
    Calls => "api.calls",
    Idle => "dist.vm.idle",
    Update => "dist.vm.update",
    Cycles => "cpu.cycles",
    Fuel => "vm.fuel",
    Collections => "vm.collections",
    Visited => "vm.gc.visited",
    HeapObjects => "vm.objects",
    Resumes => "vm.resumes",
    FusedMath => "vm.fused_math",
    DrawSkipped => "video.skipped",
    Writes => "bus.writes",
    Paint => "video.paint_pixels",
    Blit => "video.blit_pixels",
    Clear => "video.clear_pixels",
    Glyphs => "video.glyphs",
    Samples => "audio.frames",
    Effects => "audio.sfx_samples",
    Tracks => "audio.music_samples",
    Shapes => "dist.api.shape",
    Sprites => "dist.api.sprite",
    Text => "dist.api.text",
    Graphics => "dist.api.graphics",
    Input => "dist.api.input",
    Memory => "dist.api.memory",
    Sound => "dist.api.sound",
    Math => "dist.api.math",
    Random => "dist.api.random",
    Tables => "dist.api.table",
    Strings => "dist.api.string",
    Control => "dist.api.control",
    Other => "dist.api.other",
    ;
    Collect, LocalField, FieldOperand, LocalNumber, LocalPair, EmptyScope, Exit,
    MarkLocal, MarkExpression, AssignLocal, LocalKey, WithNumber, WithLocal, Push,
    Load, LoadLocal, StoreLocal, LoadGlobal, StoreGlobal, Closure, Vararg, Enter,
    Leave, Mark, Bind, Assign, StoreMany, Index, LocalIndex, ReadField, ReadTarget,
    Method, New, Field, Append, Unary, Binary, Call, Return, Short, Branch, Jump,
    ForNext, IterCall, IterNext, DrawGate, Sample, Yield,
}

thread_local! {
    static COUNTS: [Cell<u64>; NAMES.len()] = const { [const { Cell::new(0) }; NAMES.len()] };
}

impl Counter {
    pub(crate) fn add(self, amount: u64) {
        COUNTS.with(|counts| {
            let n = &counts[self as usize];
            n.set(n.get().saturating_add(amount));
        });
    }
}

pub(crate) fn step(update: bool) {
    if update {
        Counter::Update
    } else {
        Counter::Idle
    }
    .add(1);
}

pub(super) fn native(name: &str) {
    use Counter::*;
    Calls.add(1);
    match name {
        "pset" | "line" | "circ" | "circfill" | "oval" | "ovalfill" | "rect" | "rectfill"
        | "rrect" | "rrectfill" => Shapes,
        "spr" | "sspr" | "map" | "mapdraw" | "tline" => Sprites,
        "print" | "cursor" => Text,
        "cls" | "camera" | "color" | "clip" | "fillp" | "pal" | "palt" | "pget" | "sget"
        | "sset" | "mget" | "mset" | "fget" | "fset" => Graphics,
        "btn" | "btnp" => Input,
        "memcpy" | "memset" | "peek" | "poke" | "peek2" | "poke2" | "peek4" | "poke4"
        | "reload" | "cstore" | "cartdata" | "dget" | "dset" => Memory,
        "sfx" | "music" => Sound,
        "min" | "max" | "mid" | "ceil" | "flr" | "cos" | "sin" | "atan2" | "sqrt" | "abs"
        | "sgn" | "band" | "bor" | "bxor" | "bnot" | "shl" | "shr" | "lshr" | "rotl" | "rotr" => {
            Math
        }
        "rnd" | "srand" => Random,
        "add" | "del" | "deli" | "count" | "next" | "inext" | "rawlen" | "setmetatable"
        | "getmetatable" | "rawget" | "rawset" | "rawequal" | "unpack" | "pack" => Tables,
        "tostring" | "tostr" | "tonum" | "sub" | "chr" | "ord" | "split" => Strings,
        s if s.starts_with("string.") => Strings,
        "cocreate" | "coresume" | "costatus" | "yield" | "flip" | "stop" | "run" => Control,
        _ => Other,
    }
    .add(1);
}

/// Drain one host interval. Every series is present even when idle.
pub fn take() -> Vec<(&'static str, u64)> {
    COUNTS.with(|counts| {
        NAMES
            .iter()
            .zip(counts)
            .map(|(&name, count)| (name, count.replace(0)))
            .collect()
    })
}
