"""Optional small diagnostic hook for stable, named PICO-8 callbacks.

This is not native input. Only the default btnp delay and period are modeled;
checked replay rejects changed repeat registers and ambiguous flips. Direct flip() calls
inside callbacks also advance the input. Audio reports each elapsed interval
before a guest flip or on return from the update, before drawing. Check repeatability, completion and output length.
"""
import re


# Mask comments and strings without changing byte offsets in the original Lua.
_NONCODE = re.compile(rb'''(?:--)?\[(=*)\[.*?\]\1\]
                        | (?:--|//)[^\n]*
                        | "(?:\\.|[^"\\])*" | '(?:\\.|[^'\\])*' ''', re.S | re.X)
_UPDATE = re.compile(rb'\bfunction\s+_update(?:60)?\s*\(\s*\)')
_FLIP = re.compile(rb'(?<![\w.:])flip\s*\(\s*\)')


# A callback delegating to a single call has one unconditional return
# point. Insert its clock there instead of adding a second Lua function.
_DELEGATE = re.compile(rb'\s*[a-zA-Z_]\w*(?:\.[a-zA-Z_]\w*)*\s*\(\s*\)\s*(?=end\b)')


def _repeat_flips(lua, code, flips):
    # At the end of a repeat body, resume and sample the next mask
    # before the until condition. Reject aliases and conditional calls.
    if not flips or len(flips) != len(re.findall(rb'\bflip\b', code)):
        return False
    for call in flips:
        start = lua.rfind(b'\n', 0, call.start()) + 1
        if lua[start:call.start()].strip() or not re.match(rb'[ \t]*\n\s*until\b', lua[call.end():]):
            return False
    return True


def _indexed_reads(lua, code):
    for ref in re.finditer(rb'\bbtnp\b', code):
        if not re.match(rb"""\s*(?:\(\s*[0-5]\s*[,)]|"[0-5]"|'[0-5]')""", lua[ref.end():]):
            return False
    return True


def _packed(masks, stride):
    # Low byte for poke(), high byte for btnp(). Lua must use integer division
    # to unpack: a right shift would leave the low byte in the fractional bits.
    # Ages are in 60 Hz steps, regardless of callback frequency.
    ages = [-stride] * 6
    for mask in masks:
        edges = 0
        for button, age in enumerate(ages):
            bit = 1 << button
            age = age + stride if mask & bit else -stride
            ages[button] = age
            if age == 0 or (age >= 30 and (age - 30) % 8 == 0):
                edges |= bit
        yield str(mask | edges << 8)


def instrument(cart: bytes, inputs: bytes, stride: int, audio: bool, *,
               screens=False, checked=False, host=None) -> bytes:
    """Instrument a converted .p8 without minifying it. Inputs are hex P1 masks."""
    if type(stride) is not int or stride not in (1, 2):
        raise ValueError('expected stride 1 or 2')
    if not isinstance(audio, bool):
        raise ValueError('expected a boolean audio flag')
    if not re.fullmatch(rb'(?:[0-3][0-9a-fA-F]){1,3600}', inputs):
        raise ValueError('expected 1-3600 six-bit P1 masks in hex')
    header, marker, rest = cart.replace(b'\r\n', b'\n').partition(b'__lua__\n')
    if not marker or b'__rf_' in rest or re.search(rb'(?mi)^\s*#include\b', rest):
        raise ValueError('expected a standalone callback cart with no reserved __rf_ names')
    section = re.search(rb'(?m)^__[a-z0-9]+__$', rest)
    end = section.start() if section else len(rest)
    lua = rest[:end]
    code = _NONCODE.sub(lambda m: b' ' * len(m[0]), lua)
    update = _UPDATE.search(code)
    callback = b'_update60' if stride == 1 else b'_update'
    if (not update or re.findall(rb'\b_update(?:60)?\b', code) != [callback]
            or re.search(rb'\blocal\s+function\s+_update(?:60)?\b', code)):
        raise ValueError('expected one stable named update callback matching stride')

    if re.search(rb'\bfunction\s+flip\b|(?<![\w.:])flip\s*=(?!=)', code):
        raise ValueError('cannot instrument a replacement flip function')
    if host is not None and not (checked and screens and stride == 2):
        raise ValueError('host capture requires checked 30 Hz screens')
    flips = list(_FLIP.finditer(code))
    # Only inline a standalone yield: expanding a call inside an expression
    # or a one-line conditional could move the clock outside its branch.
    loop = (stride == 1 and len(flips) == 1
            and re.search(rb'\bdo\s*$', code[:flips[0].start()]) is not None
            and re.match(rb'\s*end\b', code[flips[0].end():]) is not None
            and len(re.findall(rb'\bflip\b', code)) == 1)
    delegate = _DELEGATE.match(lua, update.end()) if stride == 2 and not flips else None
    stacked = (audio and loop) or (delegate and (audio or (screens and checked)))
    pads = bytes.fromhex(inputs.decode())
    if checked:
        if (not loop and re.search(rb'\bflip\b', code)
                and not (stride == 1 and _repeat_flips(lua, code, flips))):
            raise ValueError('explicit flip not supported in checked replay')
        if stride == 2 and pads[::2] != pads[1::2]:
            raise ValueError('expected paired 30 Hz inputs')
    masks = pads[::stride]
    words = list(_packed(masks, stride))
    packed = ','.join(reversed(words) if stacked else words)
    init = f'local __rf_pads,__rf_step,__rf_edges=split("{packed}"),0,0'
    advance = '__rf_step+=1 __rf_edges=__rf_pads[__rf_step]'
    if screens:
        if audio:
            raise ValueError('choose either audio or screens')
        # Screen-only probes need no counter. Take the previous observation
        # before consuming the next mask, including on the final boundary.
        init = f'local __rf_pads,__rf_edges=split("{packed}")'
        advance = '__rf_edges=deli(__rf_pads)' if stacked else '__rf_edges=deli(__rf_pads,1)'
        clock = "if __rf_edges then extcmd('screen',1) end"
        start = finish = ''
    elif audio and stacked:
        # Pop in input order and use the remaining length as the clock.
        # Avoid a second counter and wrapper near the guest token limit.
        init = f'local __rf_pads,__rf_edges=split("{packed}")'
        clock = "if not __rf_edges then extcmd('audio_rec') end"
        advance = '__rf_edges=deli(__rf_pads)'
        prefix = 'p' if stride == 2 else 'r'
        elapsed = f"printh('retroflux:clock:{prefix}'..#__rf_pads)"
        start = ''
        finish = "extcmd('audio_end',1)"
    elif audio:
        step = '__rf_step' if stride == 1 else '__rf_step*2'
        elapsed = f"printh('retroflux:clock:'..{step})"
        clock = ''
        start = "if __rf_step==1 then extcmd('audio_rec') end"
        finish = "extcmd('audio_end',1)"
    else:
        # Keep the unminified capture commands compatible with screen_hook.
        clock = ''
        start = "if __rf_step==1 then extcmd('rec_frames') end"
        finish = "extcmd('screen',1) extcmd('video',1)"
    if checked:
        # The packed high bytes are valid only at the default repeat
        # settings. Reject any other delay or period before consuming input.
        # Unary % is PICO-8's two-byte peek.
        guard = 'assert(%0x5f5c==0) ' if stacked else 'if peek2(0x5f5c)!=0 then stop() end '
        advance = guard + advance
    if host is not None:
        # Read the previous result before checking completion, including
        # after a skipped draw. Observe the next odd step before input.
        if stacked:
            # Zero masks are truthy. Clear the pending word only after a
            # completed draw, so a skipped draw remains observable.
            start = "extcmd('screen',1)"
        else:
            init += '\nlocal __rf_pending'
            clock = "if __rf_pending then extcmd('screen',1) end"
            start = "extcmd('screen',1) __rf_pending=true"
    # Keep mask reads unless every reference calls btnp with a literal index.
    buttons = 'local e=(p or 0)==0 and __rf_edges or 0 return not b and e or e&1<<b!=0'
    if not screens and not re.search(rb'\bbtnp\b(?!\s*\(\s*[0-5]\s*[,\)])', code):
        buttons = 'return (p or 0)==0 and __rf_edges&1<<b!=0'
    unpack = '__rf_edges\\=256'
    if stacked and (_indexed_reads(lua, code) or (loop and not re.search(
            rb'\bbtnp\b(?!\s*\(\s*(?:[0-5]|[a-zA-Z_]\w*)\s*[,\)])', code))):
        # Indexed reads can test the high byte directly. Screen probes
        # independently exercise the full mask implementation.
        buttons = 'return (p or 0)==0 and (__rf_edges or 0)&256<<b!=0'
        unpack = ''
    prelude = f'''srand(1)
{init}
function btnp(b,p)
 {buttons}
end
'''
    tick = f'''
 {clock}
 {advance}
 if not __rf_edges then
  {finish}
  printh('retroflux:complete:{stride}')
  stop()
 end
 {start}
 poke(0x5f4c,__rf_edges)
 {unpack}
'''
    if host is not None:
        draw = re.search(rb'\bfunction\s+_draw\s*\(\s*\)', code)
        if (not draw or len(re.findall(rb'\b_draw\b', code)) != 1
                or re.search(rb'\blocal\s+function\s+_draw\b', code)):
            raise ValueError('expected a stable draw callback')
        edits = [(update.end(), update.end(), tick.encode())]
        if not host:
            pending = b'__rf_edges' if stacked else b'__rf_pending'
            capture = b" extcmd('screen',1) " + pending + b"=false "
            simple = _DELEGATE.match(lua, draw.end())
            if simple:
                edits.append((simple.end(), simple.end(), capture))
            else:
                wrapper = b' __rf_render()' + capture + b'end function __rf_render() '
                edits.append((draw.end(), draw.end(), wrapper))
        for begin, stop, replacement in sorted(edits, reverse=True):
            lua = lua[:begin] + replacement + lua[stop:]
        return header + marker + prelude.encode() + lua + rest[end:]
    if audio:
        yield_call = b'__rf_flip()'
        # Print before yielding, not on resume: otherwise the next update
        # can launch an effect before the host services the previous clock.
        if flips:
            prelude += ('function __rf_tick()' + tick + 'end\n'
                        f'function __rf_clock() {elapsed} end\n')
            if loop:
                yield_call = b'__rf_clock() flip() __rf_tick()'
            else:
                prelude += 'function __rf_flip() __rf_clock() flip() __rf_tick() end\n'
            tick, elapsed = ' __rf_tick() ', '__rf_clock()'
        wrapper = f'{tick}__rf_update() {elapsed} end function __rf_update() '
        edits = [(m.start(), m.end(), yield_call) for m in flips]
        if delegate:
            edits.append((update.end(), update.end(), tick.encode()))
            edits.append((delegate.end(), delegate.end(), f' {elapsed} '.encode()))
        else:
            edits.append((update.end(), update.end(), wrapper.encode()))
        for begin, stop, replacement in sorted(edits, reverse=True):
            lua = lua[:begin] + replacement + lua[stop:]
        return header + marker + prelude.encode() + lua + rest[end:]
    sites = [update.end(), *(m.end() for m in flips)]
    if len(sites) > 1:
        prelude += 'function __rf_tick()' + tick + 'end\n'
        tick = ' __rf_tick() '
    for site in sorted(sites, reverse=True):
        lua = lua[:site] + tick.encode() + lua[site:]
    return header + marker + prelude.encode() + lua + rest[end:]
