"""Pace the macOS desktop player's public SDL disk output via FIFO backpressure."""
import os
import select
import subprocess
import sys
import time

# A callback covers twelve whole 183-sample ticks (mono s16). One 60 Hz
# step earns 735 bytes. The disk writer flushes whole 4 KiB pages; on this
# host the initial blocked write already includes three callbacks of lead.
# Prime one more during boot, before counting guest updates.
BUFFER = 2196
PAGE = 4096
MARK = b'retroflux:clock:'
DONE = b'retroflux:complete:'


def drain_size(step):
    packets = step * 735 // (2 * BUFFER)
    return ((packets + 4) * 2 * BUFFER + PAGE - 1) // PAGE * PAGE


def lines(stream, deadline):
    partial = b''
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([stream], [], [], remaining)[0]:
            raise ValueError('timed out waiting for audio capture')
        chunk = os.read(stream.fileno(), 4096)
        if not chunk:
            raise ValueError('desktop player exited before audio capture finished')
        *complete, partial = (partial + chunk).split(b'\n')
        if len(partial) > 65536:
            raise ValueError('oversized player output line')
        yield from complete


def drain(fifo, size, *, prime=False):
    deadline = time.monotonic() + (5 if prime else 1)
    while size:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([fifo], [], [], remaining)[0]:
            raise ValueError('desktop audio FIFO timed out')
        try:
            chunk = os.read(fifo, size)
        except BlockingIOError:
            continue
        if not chunk:
            raise ValueError('desktop audio FIFO underrun')
        if prime and any(chunk):
            raise ValueError('expected a silent startup page')
        size -= len(chunk)


def drive(output, fifo, steps):
    drain(fifo, PAGE, prime=True)
    previous = 0
    stride = countdown = None
    for line in output:
        if line.startswith(DONE):
            if stride and line == DONE + str(stride).encode() and steps <= previous < steps + stride:
                return stride
            raise ValueError('incomplete audio clock trace')
        if not line.startswith(MARK):
            continue
        value = line[len(MARK):]
        if countdown is None:
            countdown = value[:1] if value.startswith((b'r', b'p')) else b''
        if countdown:
            # Each pop consumes one 60 Hz step or a pair at 30 Hz.
            width = 2 if countdown == b'p' else 1
            step = previous + width
            if steps % width or value != countdown + str((steps - step) // width).encode():
                raise ValueError('invalid remaining audio clock step')
        else:
            step = int(value)
        if stride is None:
            stride = step
        if stride not in (1, 2) or step != previous + stride or previous >= steps:
            raise ValueError('invalid audio clock step')
        size = drain_size(step) - drain_size(previous)
        drain(fifo, size)
        previous = step
    raise ValueError('missing audio clock completion')


def record_paced(binary, work, code, steps, *, compact=False):
    if sys.platform != 'darwin':
        raise ValueError('paced capture requires the macOS desktop player')
    home = work / 'home'
    home.mkdir(parents=True)
    tick = b'__rf_step+=__rf_stride'
    if compact:
        if code.count(MARK) != 1 or code.count(DONE) != 1:
            raise ValueError('missing or ambiguous compact clock instrumentation')
    else:
        if code.count(tick) != 1 or MARK in code:
            raise ValueError('ambiguous audio clock instrumentation')
        code = code.replace(tick, tick + b'\n printh("retroflux:clock:"..(__rf_step-1))')
    (work / 'probe.p8').write_bytes(code)
    pipe = work / 'audio.fifo'
    os.mkfifo(pipe, 0o600)
    command = [binary, '-home', home, '-root_path', work, '-desktop', work,
               '-mix_buffer_size', str(BUFFER), '-volume', '256', '-windowed', '1',
               '-width', '256', '-height', '256', '-run', 'probe.p8']
    env = {'HOME': str(home), 'PATH': '/usr/bin:/bin', 'SDL_AUDIODRIVER': 'disk',
           'SDL_DISKAUDIOFILE': str(pipe), 'SDL_DISKAUDIODELAY': '0'}
    fd = os.open(pipe, os.O_RDWR | os.O_NONBLOCK)
    try:
        with subprocess.Popen(command, cwd=work, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as proc:
            try:
                return drive(lines(proc.stdout, time.monotonic() + 10 + steps / 60), fd, steps)
            finally:
                proc.kill()
    finally:
        os.close(fd)
