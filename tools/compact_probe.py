"""Optional small diagnostic hook for stable, named PICO-8 callbacks.

This is not native input. Only the default btnp delay and period are modeled;
changes to the repeat registers are not tracked. Direct standalone flip() calls
inside callbacks also advance the input. Audio reports each elapsed interval
at the next boundary (after the draw/flip, before the next input), not at the
return from _update. Check repeatability, completion and output length.
"""
import re


# Mask comments and strings without changing byte offsets in the original Lua.
_NONCODE = re.compile(rb'''(?:--)?\[(=*)\[.*?\]\1\]
                        | (?:--|//)[^\n]*
                        | "(?:\\.|[^"\\])*" | '(?:\\.|[^'\\])*' ''', re.S | re.X)
_UPDATE = re.compile(rb'\bfunction\s+_update(?:60)?\s*\(\s*\)')
_FLIP = re.compile(rb'(?<![\w.:])flip\s*\(\s*\)')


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


def instrument(cart: bytes, inputs: bytes, stride: int, audio: bool, *, screens=False) -> bytes:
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
    masks = bytes.fromhex(inputs.decode())[::stride]
    packed = ','.join(_packed(masks, stride))
    init = f'local __rf_pads,__rf_step,__rf_edges=split("{packed}"),0,0'
    advance = '__rf_step+=1 __rf_edges=__rf_pads[__rf_step]'
    if screens:
        if audio:
            raise ValueError('choose either audio or screens')
        # Screen-only probes need no counter. Take the previous observation
        # before consuming the next mask, including on the final boundary.
        init = f'local __rf_pads,__rf_edges=split("{packed}")'
        advance = '__rf_edges=deli(__rf_pads,1)'
        clock = "if __rf_edges then extcmd('screen',1) end"
        start = finish = ''
    elif audio:
        step = '__rf_step' if stride == 1 else '__rf_step*2'
        clock = f"if __rf_step==0 then extcmd('audio_rec') else printh('retroflux:clock:'..{step}) end"
        start = ''
        # Yield once without running guest code so the host can drain the last
        # clock's buffer before the desktop player closes the WAV.
        finish = "flip() extcmd('audio_end',1)"
    else:
        # Keep the unminified capture commands compatible with screen_hook.
        clock = ''
        start = "if __rf_step==1 then extcmd('rec_frames') end"
        finish = "extcmd('screen',1) extcmd('video',1)"
    # Keep mask reads unless every reference calls btnp with a literal index.
    buttons = 'local e=(p or 0)==0 and __rf_edges or 0 return not b and e or e&1<<b!=0'
    if not screens and not re.search(rb'\bbtnp\b(?!\s*\(\s*[0-5]\s*[,\)])', code):
        buttons = 'return (p or 0)==0 and __rf_edges&1<<b!=0'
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
 __rf_edges\\=256
'''
    sites = [update.end(), *(m.end() for m in _FLIP.finditer(code))]
    if len(sites) > 1:
        prelude += 'function __rf_tick()' + tick + 'end\n'
        tick = ' __rf_tick() '
    for site in sorted(sites, reverse=True):
        lua = lua[:site] + tick.encode() + lua[site:]
    return header + marker + prelude.encode() + lua + rest[end:]
