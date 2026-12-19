#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Downloads Wycheproof's signature and AEAD vectors (https://github.com/C2SP/wycheproof, Apache-2.0) and turns them into the
lines `lector --signature-vectors FILE` reads. Usage: tools/wycheproof.py DIR, then
lector --signature-vectors DIR/vectors.txt"""
import json, os, sys, urllib.request

FILES = ['rsa_signature_2048_sha256', 'rsa_signature_2048_sha384', 'rsa_signature_4096_sha512',
         'rsa_pss_2048_sha256_mgf1_32', 'rsa_pss_2048_sha384_mgf1_48',
         'ecdsa_secp256r1_sha256', 'ecdsa_secp384r1_sha384']
# AES-GCM and ChaCha20-Poly1305: only the groups with a 96-bit nonce and a 128-bit tag, which TLS uses, and no
# AES-192, which no TLS suite has.
AEAD = {'aes_gcm': 'gcm', 'chacha20_poly1305': 'chacha'}
BASE = 'https://raw.githubusercontent.com/C2SP/wycheproof/main/testvectors_v1/'

def main(folder):
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, 'vectors.txt'), 'w') as out:
        for name in FILES:
            path = os.path.join(folder, name + '_test.json')
            if not os.path.exists(path):
                urllib.request.urlretrieve(BASE + name + '_test.json', path)
            d = json.load(open(path))
            for g in d['testGroups']:
                h = g['sha'].replace('SHA-', 'sha')
                if name.startswith('ecdsa'):
                    scheme = 'p256' if 'secp256r1' in name else 'p384'
                    key, e = g['publicKey']['uncompressed'], '-'
                else:
                    scheme = 'pss' if name.startswith('rsa_pss') else 'pkcs1'
                    key, e = g['publicKey']['modulus'], g['publicKey']['publicExponent']
                for t in g['tests']:
                    out.write(' '.join([scheme, h, key or '-', e or '-', t['msg'] or '-', t['sig'] or '-',
                                        t['result'], f"{name}#{t['tcId']}"]) + '\n')
        for name, scheme in AEAD.items():
            path = os.path.join(folder, name + '_test.json')
            if not os.path.exists(path):
                urllib.request.urlretrieve(BASE + name + '_test.json', path)
            for g in json.load(open(path))['testGroups']:
                if g['ivSize'] != 96 or g['tagSize'] != 128 or g.get('keySize', 256) == 192:
                    continue
                for t in g['tests']:
                    out.write(' '.join([scheme, '-', t['key'], t['iv'], t['aad'] or '-', t['msg'] or '-',
                                        (t['ct'] + t['tag']) or '-', t['result'], f"{name}#{t['tcId']}"]) + '\n')

if __name__ == '__main__':
    main(sys.argv[1] if len(sys.argv) > 1 else 'out/wycheproof')
