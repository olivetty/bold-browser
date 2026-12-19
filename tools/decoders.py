#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Compares lector's brotli and zstd decoders with the reference ones on the same inputs: Google's brotli (the
python3-brotli module, the same C code as the brotli tool) and libzstd (Python's compression.zstd). The inputs are
streams made by the reference encoders at every quality and window, the seed files given, and those streams damaged
(bits flipped, cut short, bytes inserted, deleted, overwritten, spliced, garbage appended).

    LECTOR=bazel-bin/lector python3 -I tools/decoders.py OUT brotli SECONDS [SEED_DIR...]
    LECTOR=bazel-bin/lector python3 -I tools/decoders.py OUT zstd SECONDS [SEED_DIR...]

Every input falls in one of: both decode to the same bytes, both refuse, lector refuses what the reference decodes,
lector decodes what the reference refuses, or both decode but to different bytes. The last two are the ones to
read first. Each disagreement is saved under OUT/KIND/CATEGORY/ with lector's message.
"""
import collections
import concurrent.futures
import glob
import hashlib
import os
import random
import subprocess
import sys
import threading
import time

LIMIT = 1 << 26  # lector --fuzz KIND-out unpacks at most this many bytes


def reference_brotli(data):
    import brotli
    d = brotli.Decompressor()
    try:
        out = d.process(data, output_buffer_limit=LIMIT + 1)
    except brotli.error as e:
        return 'refused', str(e)
    if len(out) > LIMIT:
        return 'too big', ''
    if not d.is_finished():
        return 'refused', 'not finished'
    return 'ok', out


def reference_zstd(data):
    from compression import zstd
    out, rest = [], data
    total = 0
    while True:
        d = zstd.ZstdDecompressor()
        try:
            part = d.decompress(rest, max_length=LIMIT + 1 - total)
        except zstd.ZstdError as e:
            return 'refused', str(e)
        total += len(part)
        out.append(part)
        if total > LIMIT:
            return 'too big', ''
        if not d.eof:
            return ('refused', 'not finished') if d.needs_input else ('too big', '')
        rest = d.unused_data
        if not rest:
            return 'ok', b''.join(out)


def lector(binary, kind, path):
    try:
        p = subprocess.run([binary, '--fuzz', kind + '-out', path], capture_output=True, timeout=20)
    except subprocess.TimeoutExpired:
        return 'hang', ''
    if p.returncode == 0:
        return 'ok', p.stdout
    err = p.stderr.decode('latin-1').strip()
    if p.returncode < 0 or 'panicked' in err:
        return 'crash', err[:300]
    return 'refused', err[:300]


def made_streams(kind, pages):
    """Streams made by the reference encoder, at every quality and over several windows and inputs."""
    r = random.Random(1)
    inputs = list(pages)
    inputs += [b'', b'a', bytes(70000), bytes(r.getrandbits(8) for _ in range(70000)), b'abc' * 50000,
               bytes(r.choice(b'ab ') for _ in range(200000))]
    out = []
    if kind == 'brotli':
        import brotli
        for i, data in enumerate(inputs):
            for q in range(12):
                for w in (10, 16, 22, 24):
                    if q >= 10 and w > 16 and len(data) > 300000:
                        continue
                    mode = (brotli.MODE_GENERIC, brotli.MODE_TEXT, brotli.MODE_FONT)[(q + w) % 3]
                    out.append(brotli.compress(data, mode=mode, quality=q, lgwin=w))
    else:
        from compression import zstd
        for data in inputs:
            for level in (-5, -1, 1, 3, 6, 9, 12, 15, 19, 22):
                out.append(zstd.compress(data, level=level))
            for w in (10, 17, 23):
                opts = {zstd.CompressionParameter.window_log: w, zstd.CompressionParameter.compression_level: 7,
                        zstd.CompressionParameter.checksum_flag: 1}
                out.append(zstd.compress(data, options=opts))
    return out


def mutate(data, seeds, r):
    data = bytearray(data)
    for _ in range(r.choice((1, 1, 1, 2, 3, 6))):
        n = len(data)
        how = r.randrange(9)
        if n == 0 or how == 0:
            data += bytes(r.getrandbits(8) for _ in range(r.randrange(1, 40)))
        elif how == 1:
            i = r.randrange(n)
            data[i] ^= 1 << r.randrange(8)
        elif how == 2:
            del data[r.randrange(n):]
        elif how == 3:
            i = r.randrange(n)
            data[i:i] = bytes(r.getrandbits(8) for _ in range(r.randrange(1, 8)))
        elif how == 4:
            i = r.randrange(n)
            del data[i:i + r.randrange(1, 16)]
        elif how == 5:
            i = r.randrange(n)
            data[i] = r.getrandbits(8)
        elif how == 6:
            other = r.choice(seeds)
            if other:
                i, j = r.randrange(n), r.randrange(len(other))
                data[i:] = other[j:j + r.randrange(1, 4096)]
        elif how == 7:
            i = r.randrange(n)
            chunk = data[i:i + r.randrange(1, 64)]
            data[i:i] = chunk
        else:
            i = r.randrange(min(n, 64))
            data[i] ^= 1 << r.randrange(8)
    return bytes(data)


def main():
    out, kind, seconds = sys.argv[1], sys.argv[2], float(sys.argv[3])
    binary = os.environ.get('LECTOR', 'bazel-bin/lector')
    reference = reference_brotli if kind == 'brotli' else reference_zstd
    pages = [open(p, 'rb').read() for p in sorted(glob.glob('testdata/*.html'))]
    seeds = made_streams(kind, pages)
    for d in sys.argv[4:]:
        for p in sorted(glob.glob(os.path.join(d, '*'))):
            if os.path.isfile(p) and os.path.getsize(p) < 4 << 20:
                seeds.append(open(p, 'rb').read())
    work = os.path.join(out, kind, 'work')
    os.makedirs(work, exist_ok=True)
    counts = collections.Counter()
    reasons = collections.Counter()
    saved = collections.Counter()
    lock = threading.Lock()
    started = time.time()

    def one(n):
        r = random.Random(n * 7919 + 17)
        data = seeds[n] if n < len(seeds) else mutate(r.choice(seeds), seeds, r)
        path = os.path.join(work, '%d' % (n % 256))
        with open(path, 'wb') as f:
            f.write(data)
        mine = lector(binary, kind, path)
        theirs = reference(data)
        if mine[0] in ('crash', 'hang'):
            category = 'lector ' + mine[0]
        elif mine[0] == 'ok' and theirs[0] == 'ok':
            category = 'same' if mine[1] == theirs[1] else 'DIFFERENT OUTPUT'
        elif mine[0] == 'ok':
            category = 'lector decodes, reference ' + theirs[0]
        elif theirs[0] == 'ok':
            category = 'lector refuses, reference decodes'
        elif theirs[0] == 'too big':
            category = 'both refuse (too big)'
        else:
            category = 'both refuse'
        with lock:
            counts[category] += 1
            if n < len(seeds):
                counts['(of which made or seed streams) ' + category] += 1
            if category not in ('same', 'both refuse', 'both refuse (too big)'):
                reason = (category, mine[1][:90] if isinstance(mine[1], str) else theirs[1][:90])
                reasons[reason] += 1
                keep = os.path.join(out, kind, category.replace(' ', '-').replace(',', ''))
                os.makedirs(keep, exist_ok=True)
                name = hashlib.sha256(data).hexdigest()[:16]
                saved[reason] += 1
                if saved[reason] <= 20:  # a few of each reason, so that the rare ones are kept too
                    with open(os.path.join(keep, name), 'wb') as f:
                        f.write(data)
                    with open(os.path.join(keep, name + '.txt'), 'w') as f:
                        f.write('lector: %s %s\nreference: %s %s\n' % (
                            mine[0], mine[1] if isinstance(mine[1], str) else len(mine[1]),
                            theirs[0], theirs[1] if isinstance(theirs[1], str) else len(theirs[1])))

    n = 0
    with concurrent.futures.ThreadPoolExecutor(16) as pool:
        while n < len(seeds) or time.time() - started < seconds:
            batch = [pool.submit(one, i) for i in range(n, n + 256)]
            for b in batch:
                b.result()
            n += 256
    print('%s: %d inputs in %.0f s (%d made by the reference encoder or given as seeds)' % (
        kind, sum(v for k, v in counts.items() if not k.startswith('(')), time.time() - started, len(seeds)))
    for k, v in sorted(counts.items(), key=lambda kv: (kv[0].startswith('('), -kv[1])):
        print('  %-60s %d' % (k, v))
    if reasons:
        print('lector\'s reasons where the two disagree:')
        for (category, why), v in reasons.most_common(25):
            print('  %6d  %s: %s' % (v, category, why))


if __name__ == '__main__':
    main()
