#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Runs x509-limbo (https://github.com/C2SP/x509-limbo, Apache-2.0) against lector's certificate checks.
Usage: tools/limbo.py LIMBO_JSON OUT_DIR. Only server validation with a DNS or IP name is run; cases that ask for
something lector does not do (another key usage, client certificates, CRLs, a chain depth limit) are skipped and
counted."""
import base64, collections, datetime, json, os, re, ssl, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
LECTOR = os.environ.get('LECTOR', os.path.join(HERE, '..', 'bazel-bin', 'lector_fast'))


def der(pem):
    return ssl.PEM_cert_to_DER_cert(pem).hex()


def main(path, out):
    os.makedirs(out, exist_ok=True)
    cases = json.load(open(path))['testcases']
    skipped = collections.Counter()
    lines, expected = [], {}
    now = int(datetime.datetime.now(datetime.timezone.utc).timestamp())
    for t in cases:
        name = t.get('expected_peer_name')
        why = None
        if t['validation_kind'] != 'SERVER':
            why = 'client validation'
        elif not name or name['kind'] not in ('DNS', 'IP'):
            why = 'no DNS or IP name'
        elif t.get('crls'):
            why = 'CRLs'
        elif t.get('max_chain_depth') is not None:
            why = 'a chain depth limit'
        elif t.get('key_usage'):
            why = 'a key usage asked'
        elif [e for e in (t.get('extended_key_usage') or []) if e != 'serverAuth']:
            why = 'another extended key usage asked'
        if why:
            skipped[why] += 1
            continue
        when = now
        if t.get('validation_time'):
            when = int(datetime.datetime.fromisoformat(t['validation_time'].replace('Z', '+00:00')).timestamp())
        joined = lambda l: ','.join(der(p) for p in l) or '-'
        lines.append(' '.join([t['id'], str(when), name['value'], joined(t['trusted_certs']),
                               joined(t['untrusted_intermediates']), der(t['peer_certificate'])]))
        expected[t['id']] = (t['expected_result'], t.get('features') or [], t.get('description', ''))
    open(os.path.join(out, 'cases.txt'), 'w').write('\n'.join(lines) + '\n')
    got = subprocess.run([LECTOR, '--limbo', os.path.join(out, 'cases.txt')], capture_output=True, text=True)
    answers = dict(l.split(' ', 1) for l in got.stdout.splitlines() if ' ' in l)
    agree = collections.Counter()
    wrong = []
    for cid, (want, features, desc) in expected.items():
        a = answers.get(cid, 'NO ANSWER')
        ok = a == 'ok'
        if (want == 'SUCCESS') == ok:
            agree[cid.split('::')[0]] += 1
        else:
            wrong.append((cid, want, a, features, desc))
    with open(os.path.join(out, 'wrong.txt'), 'w') as f:
        for w in wrong:
            f.write(f'{w[0]}\texpected {w[1]}\tlector: {w[2]}\tfeatures {w[3]}\n\t{w[4][:300]}\n')
    print(f'ran {len(expected)} cases (exit {got.returncode}), skipped {sum(skipped.values())}: {dict(skipped)}')
    print(f'agree {sum(agree.values())}, disagree {len(wrong)}')
    by = collections.Counter((w[0].split('::')[0], w[1]) for w in wrong)
    print('disagreements by group and expected answer:', dict(by))


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
