#[path = "../examples/support/mod.rs"]
mod support;
use native_retroflux_pico::{BUTTONS, Core};
use retroflux_sdk::Content;
use retroflux_test_host::TestHost;

fn load(source: &[u8]) -> TestHost<Core> {
    TestHost::load(Content::Bytes(&support::cart(source))).unwrap()
}

const DRAW: &[u8] = b"function _init() cls(8) end function _draw() pset(1,0,7) end";

#[test]
fn palette_tables_wrap_numeric_keys_including_the_sixteenth_entry() {
    let mut host = load(
        br#"
        pal({[16]=7,[17]=9,[-1]=7})
        if peek(0x5f00)==23 and peek(0x5f01)==9 and peek(0x5f0f)==7 then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn nested_shorthand_stops_at_the_same_newline() {
    let mut host = load(b"local x=0\nif(false)x+=1 if(true)x+=2\nx+=4\nif x==4 then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn pcm_queue_reports_written_samples_across_flips() {
    let mut host = load(
        br#"
        local target=stat(109)
        local n=serial(0x808,0x4300,target)
        flip()
        if target==256 and stat(111)==target and n==256 and stat(108)==n then cls(8) end
    "#,
    );
    host.run_frames(3).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn random_registers_expose_output_before_accumulator() {
    let mut host = load(
        br#"
        srand(67)
        if $0x5f44==0x3bd8.4015 and $0x5f48==0x7c46.3af0
            and rnd()==0x0.76c8 and $0x5f44==0xbc5b.76c8 then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn official_zero_range_preserves_the_first_seeded_draw() {
    let mut host = load(b"srand(1) if rnd(0)==0 and rnd(8)==0x0007.14b7 then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn official_clock_distinguishes_startup_and_both_callback_rates() {
    for (callback, first, second) in [
        ("_update60", "0x0.0ccc", "0x0.1111"),
        ("_update", "0x0.1111", "0x0.1999"),
    ] {
        let source = format!(
            "local boot=t() local prev function {callback}() if boot==0x0.0888 and prev=={first} and t()=={second} then cls(8) end prev=t() end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(5).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes(),
            "{callback}"
        );
    }
}

#[test]
fn random_seeds_ignore_the_sign_bit_before_zero_substitution() {
    let mut host=load(b"srand(-101) a=rnd() srand(-0.5) b=rnd() srand(0x8000) if a==0x0.7416 and b==0x0.8358 and rnd()==0x0.8474 then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn table_random_uses_eight_fractional_bits() {
    let mut host=load(b"srand(1) local a={1,2,3,4,5,6,7,8,9,10,11,12,13} if rnd(a)==4 and rnd(a)==8 and rnd(a)==2 then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn repeated_upvalue_reads_count_toward_startup_time() {
    let mut host = load(
        br#"
        local a=1
        local function read() return a,a,a,a,a,a,a,a end
        for j=1,15000 do read() end
        if t()==0x0.1111 then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn string_decoding_advances_the_startup_clock() {
    let mut host = load(
        br#"
        local a='a' local b='b'
        for i=1,10000 do a=a..b end
        local first=t()
        for i=1,6000 do a=a..'x' end
        local second=t()
        for i=1,100 do local piece=sub(a,1,4000) end
        local third=t()
        if first==0x0.3333 and second==0x0.8000 and third==0x0.9111 then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn startup_work_advances_the_clock_in_thirtieths() {
    for (callback, ticks, time) in [("_update60", 2, "0x0.1555"), ("_update", 3, "0x0.1999")] {
        let source = format!(
            "function _init() for i=1,10 do spr(0,0,0,16,16) end boot=t() end function {callback}() if boot==0x0.1111 and t()=={time} then cls(8) end end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(ticks).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes(),
            "{callback}"
        );
    }
}

#[test]
fn reset_reinstalls_the_same_cart_and_cold_phase() {
    let mut host = load(DRAW);
    let cold = host.capture_state().unwrap();
    host.run_frames(5).unwrap();
    let running = host.capture_state().unwrap();
    assert_ne!(cold, running);
    host.reset().unwrap();
    assert_eq!(host.capture_state().unwrap(), cold);
    host.run_frames(5).unwrap();
    assert_eq!(host.capture_state().unwrap(), running);
}

#[test]
fn large_live_guest_fits_the_fixed_checkpoint_and_resumes() {
    // Shared strings are cheap in the guest but expand into repeated byte arrays in JSON.
    let source = br#"
        local s='abcd'
        for i=1,8 do s=s..s end
        local t={}
        for i=1,800 do t[i]=s end
        flip()
        cls(#t[800]/128)
    "#;
    let mut host = load(source);
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    let mut branch = load(source);
    branch.restore_state(&state).unwrap();
    branch.run_frames(1).unwrap();
    assert_eq!(
        &branch.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn rewind_before_first_global_access_preserves_cycle_accounting() {
    let source = b"function _draw() local x=-8 cls(abs(x)) end";
    let mut host = load(source);
    host.run_frames(2).unwrap();
    let before = host.capture_state().unwrap();
    host.run_frames(1).unwrap();
    let after = host.capture_state().unwrap();
    host.restore_state(&before).unwrap();
    host.run_frames(1).unwrap();
    assert!(host.capture_state().unwrap() == after);
}

#[test]
fn fresh_instances_restore_at_load_init_and_both_frame_phases() {
    for prefix in 0..4 {
        let mut witness = load(DRAW);
        witness.run_frames(prefix).unwrap();
        let state = witness.capture_state().unwrap();
        let mut branch = load(DRAW);
        for _ in 0..2 {
            branch.restore_state(&state).unwrap();
            assert_eq!(branch.capture_state().unwrap(), state);
            branch.run_frames(3).unwrap();
        }
        let before = witness.audio.samples().len();
        witness.run_frames(3).unwrap();
        let samples = &witness.audio.samples()[before..];
        assert_eq!(branch.audio.samples(), samples.repeat(2));
        assert_eq!(branch.video.last_frame(), witness.video.last_frame());
        assert_eq!(
            branch.capture_state().unwrap(),
            witness.capture_state().unwrap()
        );
    }
}

#[test]
fn wrong_cart_and_corruption_leave_continuation_intact() {
    let mut host = load(DRAW);
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    // SDK session errors are terminal. Check atomicity directly on the core.
    use retroflux_sdk::Emulator;
    let mut core = Core::load(Content::Bytes(&support::cart(DRAW))).unwrap();
    core.unserialize(&state).unwrap();
    let mut damaged = state.clone();
    damaged[200] ^= 1;
    for bad in [damaged, load(b"cls(1)").capture_state().unwrap(), vec![0]] {
        assert!(core.unserialize(&bad).is_err());
        let mut after = vec![0; Core::STATE_BYTES];
        core.serialize(&mut after).unwrap();
        assert_eq!(after, state);
    }
}

#[test]
fn rejects_absent_truncated_empty_or_invalid_content() {
    assert!(TestHost::<Core>::load(Content::None).is_err());
    let png = support::cart(DRAW);
    for bytes in [&[0][..], &png[..png.len() - 8], &support::cart(b"")] {
        assert!(TestHost::<Core>::load(Content::Bytes(bytes)).is_err());
    }
}

#[test]
fn malformed_syntax_fails_on_first_resume_without_presenting_a_partial_frame() {
    let mut host = load(b"cls(8) function _draw() x+= end");
    host.run_frames(1).unwrap();
    assert!(host.run_frames(1).is_err());
    assert_eq!(host.video.presentations(), 1);
}

#[test]
fn sixty_hz_callback_draws_on_init_and_late_palette_writes_recolor_pixels() {
    let mut host = load(
        b"function _update60() cls(1) end function _draw() poke(0x6000,0x12) poke(0x5f12,8) end",
    );
    host.run_frames(2).unwrap();
    let frame = host.video.last_frame().unwrap();
    assert_eq!(&frame.data[..2], &0xf809_u16.to_ne_bytes());
    assert_eq!(&frame.data[2..4], &0x194a_u16.to_ne_bytes());
}

#[test]
fn unpack_reads_raw_slots_while_lua_sequence_helpers_follow_index() {
    let mut host=load(b"local t=setmetatable({1},{__index={[2]=8}}) local a,b=unpack(t,1,2) deli(t) if a==1 and b==nil then cls(rawget(t,1)) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn paused_coroutine_survives_snapshot_and_returns_to_caller() {
    let mut host=load(b"local co=cocreate(function() local ink=yield(1) return ink end) local ok,c=coresume(co) cls(c) flip() ok,c=coresume(co,8) if ok then cls(c) end flip()");
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0x194a_u16.to_ne_bytes()
    );
    host.restore_state(&state).unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn globals_survive_field_shifts_and_rewinding_to_an_older_layout() {
    let mut host = load(
        br#"
        spare=1 ink=8 other=3
        function paint() ink+=1 cls(ink) end
        paint() flip()
        spare=nil paint() flip()
        ink=nil ink=7 paint() flip()
    "#,
    );
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    let first = host.video.last_frame().unwrap().data.to_vec();
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
    host.restore_state(&state).unwrap();
    host.run_frames(1).unwrap();
    assert_ne!(host.video.last_frame().unwrap().data, first);
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn indexed_fields_keep_iteration_order_after_deletion_and_reinsertion() {
    let mut host = load(
        br#"
        local t={}
        for i=1,40 do t['k'..i]=i end
        local function read(x) return x.k33 end
        local before=read(t)
        t.k3=nil t.k3=42 t.k33=8
        local last,count=nil,0
        for k,v in pairs(t) do last=k count+=1 end
        if before==33 and read(t)==8 and t.k3==42 and count==40 and last=='k3' then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn captured_names_and_local_environments_shadow_globals() {
    let mut host = load(
        br#"
        ink=3
        local function outer(ink)
            return function() ink+=1 return ink end
        end
        local next_ink=outer(6)
        do local _ENV={ink=next_ink()} ink+=1 cls(ink) end
        if ink!=3 or next_ink()!=8 then cls(0) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn closure_mutation_survives_yield_and_restore() {
    let mut host = load(
        b"local x=0 local function draw() x+=1 pset(x,0,8) end while true do draw() flip() end",
    );
    host.run_frames(2).unwrap();
    let saved = host.capture_state().unwrap();
    host.run_frames(1).unwrap();
    let pixels = host.video.last_frame().unwrap().data.to_vec();
    assert_eq!(&pixels[4..6], &0xf809_u16.to_ne_bytes());
    host.restore_state(&saved).unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(host.video.last_frame().unwrap().data, pixels);
}

#[test]
fn pset_and_pget_floor_negative_subpixel_coordinates() {
    let mut host = load(b"pset(-0.72,62,7) if pget(-0.72,62)==0 then pset(1,62,8) end");
    host.run_frames(2).unwrap();
    let offset = 62 * 128 * 2;
    let data = &host.video.last_frame().unwrap().data;
    assert_eq!(&data[offset..offset + 2], &0_u16.to_ne_bytes());
    assert_eq!(&data[offset + 2..offset + 4], &0xf809_u16.to_ne_bytes());
}

#[test]
fn functional_index_resolves_methods_and_preserves_receiver() {
    let mut host=load(b"local t=setmetatable({ink=8},{__index=function(t,k) if k=='paint' then return function(self) cls(self.ink) end end end}) t:paint()");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn chained_index_keeps_both_receivers_across_a_suspended_method_lookup() {
    let mut host = load(
        br#"
        local proxy={ink=2}
        setmetatable(proxy,{__index=function(obj,k)
            flip()
            if obj==proxy and k=='paint' then
                return function(self) cls(self.ink) end
            end
        end})
        local t=setmetatable({ink=8},{__index=proxy})
        t:paint()
    "#,
    );
    host.run_frames(2).unwrap();
    let saved = host.capture_state().unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
    host.restore_state(&saved).unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn cyclic_index_chain_stops_at_the_guest_walk_limit() {
    let mut host = load(b"local t={} setmetatable(t,{__index=t}) cls(t.ink)");
    host.run_frames(1).unwrap();
    assert!(
        host.run_frames(1)
            .unwrap_err()
            .to_string()
            .contains("cyclic __index")
    );
}

#[test]
fn vector_arithmetic_dispatches_left_and_right_metamethods() {
    let mut host=load(b"local mt={} function mt.__mul(a,b) return {x=a*b.x} end function mt.__add(a,b) return {x=a.x+b.x} end local v=setmetatable({x=2},mt) cls((v+3*v).x)");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn print_nil_is_distinct_from_the_literal_string() {
    let mut host = load(b"print(nil,1,0,7) print('[nil]',1,8,7) print('nil',1,16,7)");
    host.run_frames(2).unwrap();
    let frame = host.video.last_frame().unwrap();
    let rows = |y: usize| &frame.data[y * 256..(y + 6) * 256];
    assert!(rows(0) == rows(8));
    assert!(rows(0) != rows(16));
}

#[test]
fn temporary_table_result_does_not_inherit_sandbox_fields() {
    let mut host = load(b"ink=3 obj={} function _init() cls(obj.ink or 8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn missing_local_table_fields_do_not_resolve_global_bindings() {
    let mut host=load(b"ink=8 local t={} local key='ink' if t.ink==nil and t[key]==nil and t.cls==nil then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn queued_cart_waits_for_action_release_before_forwarding_input() {
    let mut host = load(b"function _update60() cls(btn(0) and 8 or 1) end");
    for action in [1, 1, 1, 0, 0] {
        host.input
            .push([((0, BUTTONS[0]), 1), ((0, BUTTONS[5]), action)].into());
    }
    host.run_frames(4).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0x194a_u16.to_ne_bytes()
    );
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn button_edges_and_repeat_follow_callback_rate_not_draw_polls() {
    for (callback, stride) in [("_update60", 1), ("_update", 2)] {
        for (delay, rate) in [(0, 0), (3, 2), (255, 1)] {
            let source = format!(
                "poke(0x5f5c,{delay},{rate}) function {callback}() cls(btnp(1) and 8 or 1) end function _draw() end"
            );
            let mut host = load(source.as_bytes());
            host.run_frames(1).unwrap();
            for age in 0..42 {
                for _ in 0..stride {
                    host.input.push([((0, BUTTONS[1]), 1)].into());
                }
                host.run_frames(stride).unwrap();
                let repeat = match delay {
                    0 => age >= 30 / stride && (age - 30 / stride) % (8 / stride) == 0,
                    3 => age >= 6 / stride && (age - 6 / stride) % (4 / stride) == 0,
                    _ => false,
                };
                let expected: u16 = if age == 0 || repeat { 0xf809 } else { 0x194a };
                assert_eq!(
                    &host.video.last_frame().unwrap().data[..2],
                    &expected.to_ne_bytes(),
                    "{callback} delay={delay} age={age}"
                );
            }
        }
    }
}

#[test]
fn explicit_draw_flip_does_not_age_a_button_twice_in_one_step() {
    for (callback, stride) in [("_update60", 1), ("_update", 2)] {
        let source = format!(
            "poke(0x5f5c,2) function {callback}() cls(btnp(1) and 8 or 1) end function _draw() flip() end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(1).unwrap();
        for age in 0..=4 / stride {
            let steps = if age == 0 { stride } else { stride + 1 };
            for _ in 0..steps {
                host.input.push([((0, BUTTONS[1]), 1)].into());
            }
            host.run_frames(steps).unwrap();
            let ink: u16 = if age == 0 || age == 4 / stride {
                0xf809
            } else {
                0x194a
            };
            assert_eq!(
                &host.video.last_frame().unwrap().data[..2],
                &ink.to_ne_bytes(),
                "{callback} age={age}"
            );
        }
    }
}

#[test]
fn first_draw_shares_the_initial_thirtieth_with_boot_work() {
    for (sprites, skips) in [(0, false), (4, true), (9, false)] {
        let source = format!(
            "n=0 function _init() for i=1,{sprites} do spr(0,0,0,16,16) end end function _update60() n+=1 end function _draw() if n==1 then for i=1,5 do spr(0,0,0,16,16) end end cls(n) end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(2).unwrap();
        let first = host.video.last_frame().unwrap().data[..2].to_vec();
        host.run_frames(1).unwrap();
        assert_eq!(
            first == host.video.last_frame().unwrap().data[..2],
            skips,
            "{sprites}"
        );
    }
}

#[test]
fn cpu_stats_distinguish_guest_work_and_bound_a_budget_loop() {
    let mut host = load(
        br#"
        function _update60()
         local a,b=stat(1),stat(2)
         local x=0
         for i=1,5000 do x+=i end
         local c,d=stat(1),stat(2)
         local k=0
         while stat(1)<0.8 and k<150 do cls() k+=1 end
         local e,f=stat(1),stat(2)
         if a<0.02 and b<0.02 and c>0.07 and d<0.02
         and k>20 and k<60 and e>=0.8 and f>0.5 and f<e then cls(8) end
        end
        function _draw() end
    "#,
    );
    host.run_frames(3).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn first_30hz_update_includes_initialization_in_both_cpu_stats() {
    let mut host = load(
        br#"
        function _init()
         for i=1,40 do cls() end
        end
        function _update()
         local a,b=stat(1),stat(2)
         for i=1,20 do cls() end
         local c,d=stat(1),stat(2)
         if a>0.28 and a<0.32 and b>0.28 and b<0.32
         and c>0.43 and c<0.46 and d>0.43 and d<0.46 then cls(8) end
        end
        function _draw() end
    "#,
    );
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    host.run_frames(1).unwrap();
    host.restore_state(&state).unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn flip_resets_cpu_stats_without_switching_the_callback_rate() {
    for (start, end, expected) in [
        ("", "", "0.293"),
        ("function _update60()", "end function _draw() end", "0.586"),
    ] {
        let source = format!("{start}
            for i=1,200 do cls() end
            local over=stat(1)>1 and stat(2)>1
            flip()
            for i=1,40 do cls() end
            if over and abs(stat(1)-{expected})<0.02 and abs(stat(2)-{expected})<0.02 then cls(8) end
            flip()
            {end}");
        let mut host = load(source.as_bytes());
        host.run_frames(3).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes()
        );
    }
}

#[test]
fn explicit_flip_moves_the_overrun_check_to_the_first_flip() {
    // At 60 Hz 84 clears cost ~1.23 frames. Only work before the
    // first flip starts recovery; the final draw can extend it.
    for (before, after, skips) in [(0, 84, 0), (84, 0, 1), (84, 84, 2)] {
        let source = format!(
            "n=0 function _update60() n+=1 if n==4 then for i=1,{before} do cls() end flip() for i=1,{after} do cls() end end end function _draw() cls(n) end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(5).unwrap();
        let state = host.capture_state().unwrap();
        for replay in [false, true] {
            if replay {
                host.restore_state(&state).unwrap();
            }
            let mut prev = vec![];
            for n in 4..=9 {
                host.run_frames(1).unwrap();
                let pixel = &host.video.last_frame().unwrap().data[..2];
                assert_eq!(
                    pixel == prev,
                    (n == 5 && skips >= 1) || (n == 7 && skips == 2),
                    "{before}/{after} update {n}"
                );
                prev = pixel.to_vec();
            }
        }
    }
}

#[test]
fn table_traversal_charges_one_loop_step_per_entry() {
    for iterator in ["k,v in pairs(t)", "v in all(t)"] {
        // Official stat(1) after 56 clears and six or fourteen traversals:
        // pairs: 0.9129 / 1.0313; all: 0.9123 / 1.0299.
        for (passes, skips) in [(6, false), (14, true)] {
            let source = format!(
                r#"
            t={{}} for i=1,1024 do t[i]=i end
            n=0
            function _update60() n+=1 end
            function _draw()
                if n==2 then
                    for i=1,56 do cls() end
                    for j=1,{passes} do for {iterator} do end end
                end
                cls(n)
            end"#
            );
            let mut host = load(source.as_bytes());
            host.run_frames(3).unwrap();
            let previous = host.video.last_frame().unwrap().data[..2].to_vec();
            host.run_frames(1).unwrap();
            assert_eq!(
                previous == host.video.last_frame().unwrap().data[..2],
                skips,
                "{iterator}: {passes} passes"
            );
        }
    }
}

#[test]
fn print_work_depends_on_glyph_scale_and_visibility() {
    // Official -x stat(1): ~0.40 ordinary, ~1.16 scaled, ~0.17 offscreen.
    for (prefix, x, skips) in [("", 0, false), ("\\^p", 0, true), ("\\^p", -64, false)] {
        let source = format!(
            r#"n=0 function _update60() n+=1 end function _draw() if n==2 then for i=1,200 do print("{prefix}hello",{x},0,7) end end cls(n) end"#
        );
        let mut host = load(source.as_bytes());
        host.run_frames(3).unwrap();
        let previous = host.video.last_frame().unwrap().data[..2].to_vec();
        host.run_frames(1).unwrap();
        assert_eq!(
            previous == host.video.last_frame().unwrap().data[..2],
            skips,
            "{prefix} at {x}"
        );
    }
}

#[test]
fn over_budget_draw_doubles_updates_for_two_presentations() {
    // 0.2.7 -x: five full-screen sprites cost ~1.17 frames at 60 Hz.
    // Clipping half away or using 30 Hz leaves the same work under budget.
    for (callback, stride, x, skips) in [
        ("_update60", 1, 0, true),
        ("_update60", 1, 64, false),
        ("_update", 2, 0, false),
    ] {
        let source = format!(
            "n=0 function {callback}() n+=1 end function _draw() if n==2 then for i=1,5 do spr(0,{x},0,16,16) end end cls(n) end"
        );
        let mut host = load(source.as_bytes());
        host.run_frames(1).unwrap();
        let mut last = vec![];
        for n in 1..=7 {
            host.run_frames(stride).unwrap();
            let pixel = &host.video.last_frame().unwrap().data[..2];
            assert_eq!(
                pixel == last,
                skips && matches!(n, 3 | 5),
                "{callback} x={x} update {n}"
            );
            last = pixel.to_vec();
        }
    }
}

#[test]
fn frame_stats_report_the_callback_rate_and_overrun_recovery() {
    for (callback, rate, stride) in [("_update", 30, 2), ("_update60", 60, 1)] {
        let source = format!(
            r#"
            ok=stat(5)==43 and stat(7)==30 and stat(8)==30
            n=0
            function {callback}()
             n+=1
             local fps=(n>=3 and n<=6) and {rate}/2 or {rate}
             ok=ok and stat(7)==fps and stat(8)=={rate}
             if n==2 then for i=1,180 do cls() end end
             if n==7 and ok then cls(8) end
            end
            function _draw() end
        "#
        );
        let mut host = load(source.as_bytes());
        host.run_frames(1 + 7 * stride).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes()
        );
    }
}

#[test]
fn stop_aborts_nested_execution_and_holds_the_last_screen_across_restore() {
    let mut host = load(
        br#"
        function _update60()
         cls(8)
         local f=stop
         f("done")
         cls(1)
        end
        function _draw() cls(2) end
    "#,
    );
    host.run_frames(2).unwrap();
    let state = host.capture_state().unwrap();
    for restore in [false, true] {
        if restore {
            host.restore_state(&state).unwrap();
        }
        host.run_frames(3).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes()
        );
    }
    host.reset().unwrap();
    host.run_frames(1).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0u16.to_ne_bytes()
    );
}

#[test]
fn run_reloads_rom_and_globals_but_preserves_work_ram_and_screen() {
    let mut host = load(
        br#"
        if peek(0x4300)==0 then
         old=1
         poke(0,99) poke(0x4300,42) poke(0x8000,7)
         pal(3,1) cls(9)
         flip()
         run("again")
         cls(1)
        else
         if old==nil and peek(0)==0 and peek(0x4300)==42 and peek(0x8000)==7
         and peek(0x5f03)==3 and pget(0,0)==9 and stat(6)=="again" and t()<0.04 then cls(8) end
         stop()
        end
    "#,
    );
    host.run_frames(3).unwrap();
    let state = host.capture_state().unwrap();
    for restore in [false, true] {
        if restore {
            host.restore_state(&state).unwrap();
        }
        host.run_frames(2).unwrap();
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes()
        );
    }
}

#[test]
fn joypads_keep_independent_edges_registers_and_repeat_after_restore() {
    let mut host = load(
        br#"
        poke(0x5f5c,1)
        n=0
        function _update60()
         n+=1
         local edge=n==1 or n==3
         if btn()==513 and btnp()==(edge and 513 or 0) and btn(1,1) and btnp(1,1)==edge
         and btn(5,7) and btnp(5,7)==edge and not btn(5,8) and not btn(5,-1)
         and peek(0x5f53)==32 then cls(8) else cls(1) end
        end
    "#,
    );
    host.run_frames(1).unwrap();
    for _ in 0..3 {
        host.input.push(
            [
                ((0, BUTTONS[0]), 1),
                ((1, BUTTONS[1]), 1),
                ((7, BUTTONS[5]), 1),
            ]
            .into(),
        );
    }
    host.run_frames(1).unwrap();
    let state = host.capture_state().unwrap();
    for i in 0..3 {
        if i == 1 {
            host.restore_state(&state).unwrap();
        }
        if i != 0 {
            host.run_frames(1).unwrap();
        }
        assert_eq!(
            &host.video.last_frame().unwrap().data[..2],
            &0xf809u16.to_ne_bytes()
        );
    }
}

#[test]
fn button_register_writes_affect_held_buttons_not_sampled_edges() {
    let mut host = load(
        br#"
        poke(0x5f4c,255,255)
        if btn()==0x3f3f and btn(5,1) and not btn(6,1) and btnp()==0 then cls(8) end
    "#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}

#[test]
fn first_update60_sees_initial_direction_edge() {
    let mut host =
        load(b"function _update60() if btnp(0) then cls(8) elseif btn(0) then cls(1) end end");
    for _ in 0..2 {
        host.input.push([((0, BUTTONS[0]), 1)].into());
    }
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn button_and_fill_glyphs_are_sandbox_constants() {
    let mut host = load(b"if \x83==3 and \x97==5 and \x81==0x5a5a.8 then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn absent_keyboard_and_drop_events_are_false_not_numeric_zero() {
    let mut host = load(b"if not stat(30) and stat(31)=='' and not stat(120) then cls(8) end");
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809_u16.to_ne_bytes()
    );
}

#[test]
fn skipped_update_does_not_latch_p1() {
    let source = b"function _draw() cls(btn(4) and 8 or 0) end";
    let mut host = load(source);
    let mut witness = load(source);
    host.run_frames(3).unwrap();
    witness.run_frames(3).unwrap();
    for skipped in [true, false] {
        host.input.push([((0, BUTTONS[4]), 1)].into());
        host.run_frames(1).unwrap();
        witness.run_frames(1).unwrap();
        assert_eq!(
            host.video.last_frame() == witness.video.last_frame(),
            skipped
        );
    }
}

#[cfg(feature = "profile")]
#[test]
fn only_the_empty_wait_between_draw_and_update_skips_collection() {
    use native_retroflux_pico::profile;
    let mut host = load(
        br#"
        local items={{1}}
        function _draw()
            add(items,{2})
            if #items==3 then _update60=function() items[1]=nil end end
        end
    "#,
    );
    // BIOS, init, draw, wait, draw installs _update60, then two active steps.
    for expected in [0, 1, 1, 0, 1, 1, 1] {
        profile::take();
        host.run_frames(1).unwrap();
        assert!(profile::take().contains(&("vm.collections", expected)));
    }
}

#[cfg(feature = "profile")]
#[test]
fn counts_guest_updates_separately_from_host_calls() {
    use native_retroflux_pico::profile;
    let mut host = load(DRAW);
    profile::take();
    host.run_frames(5).unwrap();
    let counts: std::collections::BTreeMap<_, _> = profile::take().into_iter().collect();
    assert_eq!(counts["dist.vm.idle"], 3);
    assert_eq!(counts["dist.vm.update"], 2);
    assert_eq!(counts["dist.api.graphics"], 1);
    assert_eq!(counts["dist.api.shape"], 2);
    assert_eq!(counts["audio.frames"], 3 * 735);
    let drained = profile::take();
    assert_eq!(drained.len(), counts.len());
    assert!(
        drained
            .iter()
            .all(|(name, n)| counts.contains_key(name) && *n == 0)
    );
}

#[cfg(feature = "diagnostics")]
#[test]
fn watch_observes_the_actual_packed_framebuffer_write() {
    use retroflux_core::Host;
    use retroflux_sdk::{Location, NativeSession};
    use retroflux_trace::watch::Watch;
    let png = support::cart(DRAW);
    let mut observed = NativeSession::<Core>::load(Content::Bytes(&png)).unwrap();
    let mut sinks = load(DRAW);
    let mut watch = Watch::new(Location {
        region: "ram",
        offset: 0x6000,
    });
    let mut host = Host {
        input: &mut sinks.input,
        video: &mut sinks.video,
        audio: &mut sinks.audio,
        av: &mut sinks.av,
    };
    for _ in 0..3 {
        observed.step_observed(&mut host, &mut watch).unwrap();
    }
    let store = watch.last_change().unwrap();
    assert_eq!((store.frame, store.before, store.after), (3, 0x88, 0x78));
    let pixels = sinks.video.last_frame().unwrap().data.to_vec();
    sinks.run_frames(3).unwrap();
    assert_eq!(sinks.video.last_frame().unwrap().data, pixels);
}

#[test]
fn bulk_peek_and_chr_keep_results_past_eight_kib() {
    let mut host = load(
        br#"poke(8192,127)
            local s=chr(peek(0,32767))
            if #s==32767 and ord(s,8193)==127 and select('#',peek2(0,8193))==8193
                and select('#',peek4(0,8193))==8193 then cls(8) end"#,
    );
    host.run_frames(2).unwrap();
    assert_eq!(
        &host.video.last_frame().unwrap().data[..2],
        &0xf809u16.to_ne_bytes()
    );
}
