//! One release pass for tools/profile_run.py. Never time a counter build.
mod support;
use native_retroflux_pico::{BUTTONS, Core};
use retroflux_core::{Host, Session};
use retroflux_sdk::{Content, CoreError, NativeSession, Step};
use retroflux_test_host::{AudioCount, LatestAv, VideoCount, bench, conformance::Frame};
use serde_json::{Value, json};
use std::io::{self, Read};

const LIMIT: usize = 3600;

fn input(mask: u8) -> Frame {
    // The recording wire format starts with P1's little-endian joypad bits.
    let mut pad = 0u16;
    for (bit, button) in BUTTONS.into_iter().enumerate() {
        pad |= u16::from((mask >> bit) & 1) << button.id;
    }
    let mut frame = Frame::default();
    frame.0[..2].copy_from_slice(&pad.to_le_bytes());
    frame
}

fn measure(content: Content<'_>, route: &[Frame], skip: usize) -> Result<Value, CoreError> {
    let mut session = NativeSession::<Core>::load(content)?;
    let mut video = VideoCount::default();
    let mut audio = AudioCount::default();
    let mut av = LatestAv::default();
    #[cfg(not(feature = "profile"))]
    let mut times = Vec::with_capacity(route.len() - skip);
    #[cfg(feature = "profile")]
    let mut counters = std::collections::BTreeMap::<_, Vec<_>>::new();

    for (i, mut frame) in route.iter().copied().enumerate() {
        let mut host = std::hint::black_box(Host {
            input: &mut frame,
            video: &mut video,
            audio: &mut audio,
            av: &mut av,
        });
        #[cfg(feature = "profile")]
        if i == skip {
            native_retroflux_pico::profile::take(); // Exclude load and pre-roll.
        }
        #[cfg(not(feature = "profile"))]
        let start = std::time::Instant::now();
        let step = session.step(&mut host)?;
        #[cfg(not(feature = "profile"))]
        let elapsed = start.elapsed();
        if step != Step::Continue {
            return Err(format!("unexpected shutdown at step {}", i + 1).into());
        }
        if i < skip {
            continue;
        }
        #[cfg(not(feature = "profile"))]
        times.push(elapsed.as_nanos().max(1));
        #[cfg(feature = "profile")]
        for (name, count) in native_retroflux_pico::profile::take() {
            let series = counters.entry(name).or_default();
            if series.len() != i - skip {
                return Err(format!("duplicate or missing counter {name}").into());
            }
            series.push(count);
        }
    }
    #[cfg(feature = "profile")]
    return Ok(json!({"counters": counters}));
    #[cfg(not(feature = "profile"))]
    Ok(json!({"ns": times}))
}

fn main() -> Result<(), CoreError> {
    let mut args = std::env::args().skip(1);
    let first: usize = args.next().ok_or("expected first step")?.parse()?;
    let frames: usize = args.next().ok_or("expected step count")?.parse()?;
    if !(1..=LIMIT).contains(&first) || !(1..=LIMIT + 1 - first).contains(&frames) {
        return Err("window must fit steps 1-3600".into());
    }
    let end = first - 1 + frames;
    let (cart, route) = if let Some(path) = args.next() {
        let mut masks = Vec::new();
        io::stdin().take(LIMIT as u64 + 1).read_to_end(&mut masks)?;
        if args.next().is_some()
            || !(end..=LIMIT).contains(&masks.len())
            || masks.iter().any(|&m| m >= 64)
        {
            return Err("expected a cart and a complete route of six-bit P1 masks".into());
        }
        (std::fs::read(path)?, masks.into_iter().map(input).collect())
    } else {
        let cart = support::cart(b"function _draw() cls(1) pset(64,64,8) end");
        (cart, vec![Frame::default(); end.max(120)])
    };
    let content = Content::Bytes(&cart);
    let mut result = measure(content, &route[..end], first - 1)?;
    // Verify the whole route independently, including any steps after the window.
    result["digest"] = json!(bench::replay_digest::<Core>("profile", content, &route)?);
    let id = blake3::Hasher::new().update(&[1]).update(&cart).finalize();
    result["content_id"] = json!(id.to_hex().to_string());
    result["first"] = json!(first);
    println!("{result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use retroflux_core::InputSource;

    #[cfg(feature = "profile")]
    #[test]
    fn counters_exclude_pre_roll_and_previous_passes() -> Result<(), CoreError> {
        let cart = support::cart(b"function _draw() cls(1) end");
        let route = [Frame::default(); 9];
        let content = Content::Bytes(&cart);
        let full = measure(content, &route, 0)?;
        let window = measure(content, &route, 3)?;
        for (name, series) in full["counters"].as_object().unwrap() {
            assert_eq!(
                window["counters"][name].as_array().unwrap(),
                &series.as_array().unwrap()[3..]
            );
        }
        Ok(())
    }

    #[cfg(feature = "profile")]
    #[test]
    fn one_draw_counts_fused_math_and_device_work_once() -> Result<(), CoreError> {
        let cart = support::cart(
            br#"
            poke(0x3200,225,14) poke(0x3241,8,0,1) sfx(0)
            function _draw()
                local x=-4
                cls(1) rectfill(0,0,abs(x),2,7) spr(1,8,8)
            end
        "#,
        );
        let capture = measure(Content::Bytes(&cart), &[Frame::default(); 3], 0)?;
        let rows = &capture["counters"];
        for (total, prefix) in [("cpu.dispatch", "dist.cpu.op."), ("api.calls", "dist.api.")] {
            for step in 0..3 {
                let sum: u64 = rows
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(key, _)| key.starts_with(prefix))
                    .map(|(_, series)| series[step].as_u64().unwrap())
                    .sum();
                assert_eq!(rows[total][step], sum);
            }
        }
        assert_eq!(rows["cpu.dispatch"][0], 0);
        assert_eq!(rows["audio.frames"], json!([735, 0, 735]));
        assert_eq!(rows["audio.sfx_samples"][2], 735);
        assert_eq!(rows["video.clear_pixels"][2], 128 * 128);
        assert_eq!(rows["video.paint_pixels"][2], 15);
        assert_eq!(rows["video.blit_pixels"][2], 64);
        assert_eq!(rows["vm.fused_math"][2], 1);
        for group in ["graphics", "shape", "sprite", "math"] {
            assert_eq!(rows[format!("dist.api.{group}")][2], 1);
        }
        assert_eq!(rows["api.calls"][2], 4);
        assert!(rows["bus.writes"][2].as_u64().unwrap() >= 8192);
        assert!(rows["cpu.cycles"][2].as_u64().unwrap() > 128);
        Ok(())
    }

    #[test]
    fn frozen_masks_reach_the_sdk_buttons() {
        for mask in 0..64 {
            let frame = input(mask);
            for (bit, button) in BUTTONS.into_iter().enumerate() {
                assert_eq!(frame.state(0, button), i16::from((mask >> bit) & 1));
                assert_eq!(frame.state(1, button), 0);
            }
        }
    }
}
