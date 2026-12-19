# Code from pqc-rattle

These crates come from pqc-rattle (https://github.com/jiayaoqijia/pqc-rattle), commit
7fa089d7e89adf4fedb19161fb2f424315c830ce of 2026-12-20, under the GNU General Public License version 3 only
(LICENSE here). Their sources are unchanged; only the paths of the dependencies in `mlkem/BUILD.bazel` and
`mldsa/BUILD.bazel` were changed to where they are now.

| Crate | What | Used by lector for |
|---|---|---|
| `aes` | AES-128 and AES-256 encryption, bitsliced: no table, no branch on the key or the data | AES-GCM in TLS (`src/gcm.rs`) |
| `sha3` | SHA-3 and SHAKE (FIPS 202) | ML-KEM and ML-DSA |
| `mlkem` | ML-KEM-512, 768 and 1024 (FIPS 203), with the inputs of randomness passed in | the X25519MLKEM768 key share in TLS 1.3 |
| `sha2` | SHA-256 and SHA-512 | ML-DSA |
| `mldsa` | ML-DSA-44, 65 and 87 (FIPS 204) | verifying ML-DSA certificates and CertificateVerify signatures (`src/signature.rs`) |

lector is under the GNU Affero General Public License version 3 only. Section 13 of each licence allows the two to
be combined: these files stay under the GPL, and the AGPL's section 13 covers the combination.

docs/PQC-RATTLE.md says why these were taken and what was measured. tools/upstream.txt follows their repository.
`fuzz/pqc/` builds the same files with cargo, for fuzzing and for the Valgrind check only.
