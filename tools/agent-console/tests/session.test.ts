import { describe, expect, it } from 'vitest';
import { bearerToken, publicKeyFromSecret, signChallenge } from '../src/session';
import { fixture } from './fixtures';

describe('browser session primitives against Rust-generated vectors', () => {
  const { secret, publicKey, challenge, challengeSignature, bearerToken: expectedToken } = fixture.vectors;

  it('derives the same compressed public key', () => {
    expect(publicKeyFromSecret(secret)).toBe(publicKey);
  });

  it('produces the same RFC 6979 recoverable challenge signature', () => {
    expect(signChallenge(secret, challenge)).toBe(challengeSignature);
  });

  it('builds the exact SessionToken bearer JSON', () => {
    expect(bearerToken('agent_vector', publicKey)).toBe(expectedToken);
  });

  it('rejects malformed secrets without throwing elsewhere', () => {
    expect(() => publicKeyFromSecret('zz')).toThrow('invalid-hex');
    expect(() => publicKeyFromSecret('00')).toThrow('secret-must-be-32-bytes');
  });
});
