"""Listening cues for mono 22,050 Hz PCM. No alignment, pass threshold or quality score."""
import math
from pathlib import Path
import shutil
import tempfile
import wave

RATE = 22050
SIZE = 1024
HOP = SIZE // 4
BANDS = 48
WINDOW = round(0.25 * RATE / HOP)

# Radix-2 FFT, precomputing the same permutation and roots for every frame.
_REVERSE = [int(f'{i:010b}'[::-1], 2) for i in range(SIZE)]
_ROOTS = [complex(math.cos(angle), math.sin(angle))
          for angle in (-math.tau * i / SIZE for i in range(SIZE))]
_HANN = [(1 - root.real) / 2 for root in _ROOTS]
# Triangular filters equally spaced on the Mel scale, including DC and Nyquist.
_MEL = [(BANDS - 1) * math.log1p(i * RATE / SIZE / 700) / math.log1p(RATE / 1400)
        for i in range(SIZE // 2 + 1)]


def spectrum(samples, center):
    start = center - SIZE // 2
    data = [samples[start + i] * _HANN[i] if 0 <= start + i < len(samples) else 0
            for i in _REVERSE]
    half = 1
    while half < SIZE:
        for k in range(half):
            root = _ROOTS[k * SIZE // (2 * half)]
            for i in range(k, SIZE, 2 * half):
                a, b = data[i], root * data[i + half]
                data[i], data[i + half] = a + b, a - b
        half *= 2
    power = [0.0] * BANDS
    for i, band in enumerate(_MEL):
        lower = int(band)
        fraction = band - lower
        energy = abs(data[i]) ** 2
        power[lower] += energy * (1 - fraction)
        if lower + 1 < BANDS:
            power[lower + 1] += energy * fraction
    return [math.sqrt(value) for value in power]


def features(samples):
    if not samples:
        raise ValueError('empty audio')
    return [spectrum(samples, center) for center in range(0, len(samples), HOP)]


def distance(error, energy):
    # Symmetric normalized L2 distance between nonnegative band magnitudes.
    return 100 * math.sqrt(error / energy) if energy else 0.0


def compare(left, right):
    """Whole-track distance and up to three disjoint local review windows."""
    errors, energies = [], []
    for a, b in zip(left, right, strict=True):
        errors.append(sum((x - y) ** 2 for x, y in zip(a, b, strict=True)))
        energies.append(sum(x*x + y*y for x, y in zip(a, b, strict=True)))
    width = min(WINDOW, len(errors))
    # Keep near-silence from dominating the shortlist. Never gate global error.
    floor = max(energies) * width * 0.0001
    candidates = []
    for i in range(len(errors) - width + 1):
        energy = sum(energies[i:i + width])
        error = sum(errors[i:i + width])
        if energy > floor and error:
            candidates.append((i, distance(error, energy)))
    top = []
    for i, score in sorted(candidates, key=lambda item: -item[1]):
        if all(abs(i - j) >= width for j, _ in top):
            top.append((i, score))
            if len(top) == 3:
                break
    return distance(sum(errors), sum(energies)), top


def attacks(frames):
    # Positive spectral flux emphasizes new notes rather than sustained tones.
    return [sum(max(0, y - x) for x, y in zip(a, b)) for a, b in zip(frames, frames[1:])]


def lag(a, b):
    """Estimate a clear attack offset in hops, never shift the compared audio."""
    radius = 10
    if len(a) < radius * 4:
        return None
    middle = a[radius:-radius]
    power = sum(x*x for x in middle)
    scores = []
    for shift in range(-radius, radius + 1):
        offset = radius + shift
        other = b[offset:offset + len(middle)]
        norm = math.sqrt(power * sum(y*y for y in other))
        scores.append((sum(x*y for x, y in zip(middle, other)) / norm if norm else 0, shift))
    (best, shift), (runner_up, _) = sorted(scores, reverse=True)[:2]
    return shift if best >= 0.6 and best - runner_up >= 0.05 else None


def timing(left, right):
    a, b = attacks(left), attacks(right)
    half = len(a) // 2
    offsets = [lag(a[:half], b[:half]), lag(a[half:], b[half:])]
    return '/'.join('?' if n is None else f'{n * HOP * 1000 / RATE:+.1f}' for n in offsets)


def describe(frame, samples, center):
    band = max(range(BANDS), key=frame.__getitem__)
    if not frame[band]:
        return 'silent'
    hz = 700 * math.expm1(band / (BANDS - 1) * math.log1p(RATE / 1400))
    block = samples[max(0, center - SIZE // 2):center + SIZE // 2]
    rms = math.sqrt(sum(x*x for x in block) / len(block))
    label = f'~{hz:.0f} Hz' if band else '<44 Hz'
    return f'{20 * math.log10(rms / 32768):.1f} dBFS, band {label}'


def missing_sound(left, right):
    """Longest run of silent frames opposite nonzero signal, in either direction."""
    longest = length = 0
    silent = None
    cue = None
    for i, (a, b) in enumerate(zip(left, right, strict=True)):
        side = (not any(a), not any(b))
        if side[0] == side[1]:
            length = 0
            continue
        length = length + 1 if side == silent else 1
        silent = side
        if length > longest:
            longest = length
            cue = ('left' if side[0] else 'right', i + 1 - length, length)
    return cue


def report(first, second, sdk):
    if not len(first) == len(second) == len(sdk) or not first:
        raise ValueError('listening review requires equal nonempty PCM lengths')
    print('Listening diagnostic only: Mel distance 0–100, not a quality percentage')
    tracks = []
    inputs = (first, second, sdk)
    for name, pcm in zip(('A', 'B', 'SDK'), inputs):
        rails = sum(x in (-32768, 32767) for x in pcm)
        onset = next((i for i, value in enumerate(pcm) if value), None)
        print(f'  {name}: first nonzero sample {onset}, full-scale samples {rails}')
        tracks.append(features(pcm))
    for label, i, j in [('A:B', 0, 1), ('A:SDK', 0, 2), ('B:SDK', 1, 2)]:
        a, b = tracks[i], tracks[j]
        score, windows = compare(a, b)
        print(f'  {label}: {score:.3f}; attack lag early/late (ms): {timing(a, b)}')
        gap = missing_sound(a, b)
        if gap:
            side, start, length = gap
            print(f'    {side} silent at {start * HOP / RATE:.3f}s ({length} silent windows)')
        for start, local in windows:
            end = min(len(a), start + WINDOW)
            peak = max(range(start, end), key=lambda k: sum((x-y)**2 for x, y in zip(a[k], b[k])))
            left = describe(a[peak], inputs[i], peak * HOP)
            right = describe(b[peak], inputs[j], peak * HOP)
            print(f'    listen {start * HOP / RATE:.3f}s: {local:.3f}; '
                  f'peak change at {peak * HOP / RATE:.3f}s: {left} vs {right}')


def save_wavs(root, first, second, sdk):
    """Keep the three unmodified s16le streams only on explicit request."""
    dest = Path(tempfile.mkdtemp(prefix='listening-', dir=root))
    try:
        for name, raw in [('official-a', first), ('official-b', second), ('sdk', sdk)]:
            with wave.open(str(dest / f'{name}.wav'), 'wb') as output:
                output.setnchannels(1)
                output.setsampwidth(2)
                output.setframerate(RATE)
                output.writeframes(raw)
    except BaseException:
        shutil.rmtree(dest)
        raise
    return dest
