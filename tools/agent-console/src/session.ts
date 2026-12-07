//! In-memory `agent_*` session bootstrap for the playground.
//!
//! The challenge signature is RFC 6979 (deterministic) and the bearer token
//! signature matches `strangecoin_api::SessionToken::generate_signature`
//! (blake3(session_id | agent_id_bytes | secs_be64)). No secret is persisted:
//! the key lives only in the caller's signal until `clearSession()`.

import { secp256k1 } from '@noble/curves/secp256k1.js';
import { blake3 } from '@noble/hashes/blake3.js';

export function hexToBytes(hex: string): Uint8Array {
  const clean = hex.startsWith('0x') ? hex.slice(2) : hex;
  if (clean.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(clean)) {
    throw new Error('invalid-hex');
  }
  const out = new Uint8Array(clean.length / 2);
  for (let i = 0; i < out.length; i += 1) out[i] = Number.parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export function bytesToHex(bytes: Uint8Array): string {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

export function publicKeyFromSecret(secretHex: string): string {
  const secret = hexToBytes(secretHex);
  if (secret.length !== 32) throw new Error('secret-must-be-32-bytes');
  return bytesToHex(secp256k1.getPublicKey(secret, true));
}

export function signChallenge(secretHex: string, challengeHex: string): string {
  const secret = hexToBytes(secretHex);
  const challenge = hexToBytes(challengeHex);
  if (secret.length !== 32 || challenge.length !== 32) throw new Error('invalid-key-or-challenge');
  // The server signs `Message::from_digest(challenge)`: use the raw 32-byte
  // digest (prehash: false) and append the recovery byte (65 bytes total).
  const recoverable = secp256k1.sign(challenge, secret, {
    prehash: false,
    format: 'recovered',
  });
  if (recoverable.length !== 65) throw new Error('bad-signature-length');
  // noble's `recovered` format prefixes the recovery byte; rust-secp256k1's
  // RecoverableSignature::serialize_compact appends it. Match the server.
  const compact = recoverable.slice(1);
  const reordered = new Uint8Array(65);
  reordered.set(compact, 0);
  reordered[64] = recoverable[0];
  return bytesToHex(reordered);
}

// Fixed future expiry: the live agent server enforces height-based TTL on the
// durable session and skips wall-clock expiry, so no browser clock is needed.
const TOKEN_EXPIRY_SECS = 4_102_444_800;

export function bearerToken(sessionId: string, agentIdHex: string): string {
  const agentId = hexToBytes(agentIdHex);
  if (agentId.length !== 33) throw new Error('agent-id-must-be-33-bytes');
  const secs = new Uint8Array(8);
  new DataView(secs.buffer).setBigUint64(0, BigInt(TOKEN_EXPIRY_SECS));
  const preimage = new Uint8Array(sessionId.length + agentId.length + secs.length);
  preimage.set(new TextEncoder().encode(sessionId), 0);
  preimage.set(agentId, sessionId.length);
  preimage.set(secs, sessionId.length + agentId.length);
  return JSON.stringify({
    session_id: sessionId,
    agent_id: Array.from(agentId),
    expires_at: { secs_since_epoch: TOKEN_EXPIRY_SECS, nanos_since_epoch: 0 },
    signature: bytesToHex(blake3(preimage)),
  });
}
