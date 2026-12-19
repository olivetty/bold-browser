// Kyber as submitted to round 3 of the NIST process (2020-10-01), for what
// was built before ML-KEM: PQXDH in Signal and PQ3 in iMessage. Use ML-KEM for
// anything new. The encryption scheme is that of ML-KEM. The hashes around it
// differ, so neither can open the other's ciphertexts.
//
// Kyber512, Kyber768 and Kyber1024 take MLKEM512, MLKEM768 and MLKEM1024 as
// their parameters, and keys and ciphertexts have the same lengths.
//
// Unlike ML-KEM, Kyber does not check the keys that it gets.

use super::{full_dk, g, pke_decrypt, pke_encrypt, pke_keygen, Params};

/// Returns (pk, sk), from two random seeds.
pub fn keygen(p: &Params, d: &[u8; 32], z: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let parts: [&[u8]; 1] = [d];
    let (pk, sk_pke) = pke_keygen(p, &g(&parts));
    let sk = full_dk(&sk_pke, &pk, z);
    (pk, sk)
}

/// The shared key from the pre-key and the ciphertext.
fn derive(pre: &[u8; 32], c: &[u8]) -> [u8; 32] {
    let mut both = [0u8; 64];
    let h = sha3::sha3_256(c);
    let mut i = 0;
    while i < 32 {
        both[i] = pre[i];
        both[32 + i] = h[i];
        i += 1;
    }
    let mut key = [0u8; 32];
    sha3::shake256(&both, &mut key);
    key
}

/// Encapsulation from a random seed. Returns (ciphertext, shared key), or
/// None if the length of `pk` is wrong.
pub fn encaps(p: &Params, pk: &[u8], seed: &[u8; 32]) -> Option<(Vec<u8>, [u8; 32])> {
    if pk.len() != p.ek_len() {
        return None;
    }
    let m = sha3::sha3_256(seed);
    let h = sha3::sha3_256(pk);
    let parts: [&[u8]; 2] = [&m, &h];
    let kr = g(&parts);
    let c = pke_encrypt(p, pk, &m, &kr[32..64]);
    let mut pre = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        pre[i] = kr[i];
        i += 1;
    }
    let key = derive(&pre, &c);
    Some((c, key))
}

/// Decapsulation. A bad ciphertext gives a key that only the holder of the
/// secret key can compute. Returns None only if a length is wrong.
pub fn decaps(p: &Params, sk: &[u8], c: &[u8]) -> Option<[u8; 32]> {
    if sk.len() != p.dk_len() || c.len() != p.ct_len() {
        return None;
    }
    let at = 768 * p.k + 32;
    let m = pke_decrypt(p, &sk[..384 * p.k], c);
    let parts: [&[u8]; 2] = [&m, &sk[at..at + 32]];
    let kr = g(&parts);
    let again = pke_encrypt(p, &sk[384 * p.k..at], &m, &kr[32..64]);
    let mut diff = 0u8;
    let mut i = 0;
    while i < c.len() {
        diff |= c[i] ^ again[i];
        i += 1;
    }
    // mask is 0xff when diff != 0, and 0 otherwise.
    let mask = (((diff as u32).wrapping_neg() >> 8) & 0xff) as u8;
    let mut pre = [0u8; 32];
    i = 0;
    while i < 32 {
        pre[i] = (kr[i] & !mask) | (sk[at + 32 + i] & mask);
        i += 1;
    }
    Some(derive(&pre, c))
}
