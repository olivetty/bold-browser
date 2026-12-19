#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""A mutation fuzzer for lector's parsers of what comes from the network. Each case runs in its own process; a case
is a failure if lector panics, dies by a signal, or runs longer than the time limit. There is no coverage feedback
(Rattle's output cannot be instrumented here), so this finds the shallow bugs, not the deep ones.

Usage: tools/fuzz.py OUT seeds, then tools/fuzz.py OUT SECONDS_PER_KIND [KIND...]   (kinds: html gzip deflate x509 tls http h2 mcp)
Seeds come from OUT/seeds/KIND/, made by `tools/fuzz.py OUT seeds` (it reads a few servers' certificate chains with
openssl, and the saved pages given by $LECTOR_PAGES, a folder of .html files)."""
import glob, gzip, os, random, shutil, ssl, subprocess, sys, time, zlib
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
LECTOR = os.environ.get('LECTOR', os.path.join(HERE, '..', 'bazel-bin', 'lector_fast'))
LIMIT = 5.0
HOSTS = ['example.com', 'github.com', 'www.wikipedia.org', 'letsencrypt.org', 'www.anaf.ro', 'www.google.com',
         'ecc384.badssl.com', 'rsa4096.badssl.com', 'www.cloudflare.com', 'www.digicert.com']


def der_chain(host):
    out = subprocess.run(['openssl', 's_client', '-showcerts', '-connect', host + ':443', '-servername', host],
                         input=b'', capture_output=True, timeout=20).stdout.decode('latin-1')
    certs = []
    for block in out.split('-----BEGIN CERTIFICATE-----')[1:]:
        pem = '-----BEGIN CERTIFICATE-----' + block.split('-----END CERTIFICATE-----')[0] + '-----END CERTIFICATE-----'
        certs.append(ssl.PEM_cert_to_DER_cert(pem))
    return certs


def u24(n):
    return n.to_bytes(3, 'big')


def make_seeds(out):
    s = os.path.join(out, 'seeds')
    for k in ['html', 'gzip', 'deflate', 'x509', 'tls', 'http', 'h2', 'mcp']:
        os.makedirs(os.path.join(s, k), exist_ok=True)
    pages = sorted(glob.glob(os.path.join(os.environ.get('LECTOR_PAGES', ''), '*.html')), key=os.path.getsize)[:25]
    small = [b'<!doctype html><html><head><title>t</title></head><body><h1>A</h1><p>x &amp; y &#169; &copy;</p>'
             b'<ul><li>a<li>b</ul><ol><li><a href="/x?y=1#z">l</a></ol><table><tr><td>1<td>2</table>'
             b'<pre><code>if (a < b) {}</code></pre><img src=i.png alt="i"><script>var x="</div>"</script>'
             b'<style>p{}</style><!-- c --><blockquote>q</blockquote><b><i>bi</b></i></body></html>']
    texts = [open(p, 'rb').read() for p in pages] + small
    for i, t in enumerate(texts):
        open(os.path.join(s, 'html', '%03d.html' % i), 'wb').write(t)
    for i, t in enumerate(texts[:8] + small):
        t = t[:200000]
        open(os.path.join(s, 'gzip', '%03d.gz' % i), 'wb').write(gzip.compress(t, 1 + i % 9))
        open(os.path.join(s, 'deflate', '%03d.z' % i), 'wb').write(zlib.compress(t, 1 + i % 9))
        co = zlib.compressobj(6, zlib.DEFLATED, -15)
        open(os.path.join(s, 'deflate', '%03d.raw' % i), 'wb').write(co.compress(t) + co.flush())
    chains = []
    for h in HOSTS:
        try:
            chains.append(der_chain(h))
        except Exception as e:
            print('no chain from', h, e)
    n = 0
    for chain in chains:
        for c in chain:
            open(os.path.join(s, 'x509', '%03d.der' % n), 'wb').write(c)
            n += 1
    # TLS messages: ServerHellos (1.3, a HelloRetryRequest, 1.2), Certificate messages in both layouts, a signature.
    rnd = bytes(range(32))
    hrr = bytes.fromhex('cf21ad74e59a6111be1d8c021e65b891c2a211167abb8c5e079e09e2c8a8339c')
    ext13 = b'\x00\x2b\x00\x02\x03\x04' + b'\x00\x33\x00\x24\x00\x1d\x00\x20' + bytes(32)
    def sh(random, suite, ext):
        body = b'\x03\x03' + random + b'\x20' + bytes(32) + suite + b'\x00' + len(ext).to_bytes(2, 'big') + ext
        return b'\x02' + u24(len(body)) + body
    tls = [sh(rnd, b'\x13\x03', ext13), sh(hrr, b'\x13\x01', b'\x00\x2b\x00\x02\x03\x04\x00\x33\x00\x02\x00\x17'
                                           b'\x00\x2c\x00\x06\x00\x04abcd'),
           sh(rnd, b'\xc0\x2f', b'\x00\x17\x00\x00\xff\x01\x00\x01\x00')]
    for chain in chains[:4]:
        l13 = b''.join(u24(len(c)) + c + b'\x00\x00' for c in chain)
        tls.append(b'\x00' + u24(len(l13)) + l13)
        l12 = b''.join(u24(len(c)) + c for c in chain)
        tls.append(u24(len(l12)) + l12)
    tls.append(b'\x04\x03\x00\x46\x30\x44\x02\x20' + bytes(range(1, 33)) + b'\x02\x20' + bytes(range(2, 34)))
    for i, t in enumerate(tls):
        open(os.path.join(s, 'tls', '%03d.bin' % i), 'wb').write(t)
    body = small[0]
    gz = gzip.compress(body)
    chunked = b''.join(b'%x\r\n' % len(body[i:i + 100]) + body[i:i + 100] + b'\r\n' for i in range(0, len(body), 100)) + b'0\r\n\r\n'
    http = [b'HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: %d\r\n\r\n' % len(body) + body,
            b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Encoding: gzip\r\n\r\n' +
            b'%x\r\n' % len(gz) + gz + b'\r\n0\r\n\r\n',
            b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n' + chunked,
            b'HTTP/1.1 301 Moved\r\nLocation: /a/../b?c=d#e\r\nContent-Length: 0\r\n\r\n',
            b'https://user@example.com:8443/path/x?q=1#f']
    for i, t in enumerate(http):
        open(os.path.join(s, 'http', '%03d.bin' % i), 'wb').write(t)
    # HPACK header blocks of HTTP/2 answers: RFC 7541 C.4.1 (Huffman), C.5.1 (plain), C.6.1 (Huffman).
    h2 = ['828684418cf1e3c2e5f23a6ba0ab90f4ff',
          '4803333032580770726976617465611d4d6f6e2c203231204f637420323031332032303a31333a323120474d546e1768747470'
          '733a2f2f7777772e6578616d706c652e636f6d',
          '488264025885aec3771a4b6196d07abe941054d444a8200595040b8166e082a62d1bff6e919d29ad171863c78f0b97c8e9ae82'
          'ae43d3']
    for i, t in enumerate(h2):
        open(os.path.join(s, 'h2', '%03d.bin' % i), 'wb').write(bytes.fromhex(t))
    mcp = [b'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25",'
           b'"capabilities":{},"clientInfo":{"name":"f","version":"1"}}}\n'
           b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n'
           b'{"jsonrpc":"2.0","id":2,"method":"tools/list"}\n'
           b'{"jsonrpc":"2.0","id":"x\\u00e9\\n","method":"ping","params":[1,2.5e-3,true,null,{"a":[{}]}]}\n']
    for i, t in enumerate(mcp):
        open(os.path.join(s, 'mcp', '%03d.jsonl' % i), 'wb').write(t)


INTERESTING = [0, 1, 0x7f, 0x80, 0xff, 0x81, 0x82, 0x84, 0x30, 0x3c, 0x3e, 0x26, 0x22, 0x0a, 0x0d]


def mutate(data, others, r):
    d = bytearray(data)
    for _ in range(r.choice([1, 1, 1, 2, 3, 5, 10])):
        op = r.randrange(9)
        if not d:
            d = bytearray(r.randbytes(r.randrange(1, 64)))
        i = r.randrange(len(d))
        if op == 0:
            d[i] ^= 1 << r.randrange(8)
        elif op == 1:
            d[i] = r.choice(INTERESTING)
        elif op == 2:
            d[i:i] = r.randbytes(r.randrange(1, 16))
        elif op == 3:
            del d[i:i + r.randrange(1, 64)]
        elif op == 4:
            j = r.randrange(len(d))
            d[i:i] = d[j:j + r.randrange(1, 256)]
        elif op == 5:
            del d[i:]
        elif op == 6 and others:
            o = r.choice(others)
            if o:
                j = r.randrange(len(o))
                d[i:] = o[j:j + r.randrange(1, 4096)]
        elif op == 7:
            d[i] = (d[i] + r.choice([-2, -1, 1, 2])) % 256
        elif op == 8:
            d[i:i] = r.choice([b'<', b'</', b'&#', b'&', b'"', b'\x00', b'\xff\xff\xff\xff', b'<a><b><i>', b'\\u'])
    return bytes(d)


def run_case(kind, path):
    if kind == 'html':
        cmd, stdin = [LECTOR, '--stdin', 'https://example.com/dir/page'], open(path, 'rb')
    elif kind == 'mcp':
        cmd, stdin = [LECTOR, '--mcp'], open(path, 'rb')
    else:
        cmd, stdin = [LECTOR, '--fuzz', kind, path], subprocess.DEVNULL
    start = time.time()
    try:
        p = subprocess.run(cmd, stdin=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=LIMIT)
    except subprocess.TimeoutExpired:
        return 'hang', time.time() - start, ''
    finally:
        if stdin is not subprocess.DEVNULL:
            stdin.close()
    err = p.stderr.decode('latin-1')
    if p.returncode < 0 or p.returncode == 101 or 'panicked' in err:
        line = [l for l in err.splitlines() if 'panicked' in l or 'at ' in l][:2]
        return 'crash', time.time() - start, ' / '.join(line)[:200] or 'signal %d' % -p.returncode
    return 'ok', time.time() - start, ''


def fuzz(out, kind, seconds, workers=20):
    seeds = [open(p, 'rb').read() for p in sorted(glob.glob(os.path.join(out, 'seeds', kind, '*')))]
    work = os.path.join(out, 'work', kind)
    found = os.path.join(out, 'found', kind)
    os.makedirs(work, exist_ok=True)
    os.makedirs(found, exist_ok=True)
    seen, counts, slowest = {}, {'ok': 0, 'crash': 0, 'hang': 0}, 0.0
    end = time.time() + seconds

    def one(n):
        r = random.Random(n * 7919 + hash(kind) % 1000)
        data = mutate(r.choice(seeds), seeds, r)
        path = os.path.join(work, '%d' % (n % (workers * 4)))
        open(path, 'wb').write(data)
        verdict, took, what = run_case(kind, path)
        return n, data, verdict, took, what

    n = 0
    with ThreadPoolExecutor(workers) as pool:
        while time.time() < end:
            for n_, data, verdict, took, what in pool.map(one, range(n, n + workers * 10)):
                counts[verdict] += 1
                slowest = max(slowest, took if verdict == 'ok' else 0)
                if verdict != 'ok':
                    key = verdict + ':' + what
                    if key not in seen:
                        seen[key] = n_
                        open(os.path.join(found, '%s-%d' % (verdict, n_)), 'wb').write(data)
            n += workers * 10
    print(f'{kind}: {sum(counts.values())} cases, {counts["crash"]} crashes, {counts["hang"]} hangs, '
          f'slowest normal case {slowest:.2f} s, {len(seen)} distinct failures')
    for key, n_ in list(seen.items())[:5]:
        print(f'   {key[:220]}  (case {n_})')
    shutil.rmtree(work, ignore_errors=True)


if __name__ == '__main__':
    out = sys.argv[1]
    if sys.argv[2] == 'seeds':
        make_seeds(out)
    else:
        for kind in sys.argv[3:] or ['html', 'gzip', 'deflate', 'x509', 'tls', 'http', 'h2', 'mcp']:
            fuzz(out, kind, float(sys.argv[2]))
