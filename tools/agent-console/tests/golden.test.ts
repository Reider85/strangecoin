import { describe, expect, it } from 'vitest';
import { decodeAcp, timelineIndex } from '../src/acp_decode';
import { fixture } from './fixtures';

describe('recorded e2e responses (zero mocks)', () => {
  it('contains all four handler-verified ACP wire kinds', () => {
    const kinds = new Set(
      fixture.activities.map((row) => (row.details.message as { type?: string }).type),
    );
    expect([...kinds].sort()).toEqual([
      'ACP_NEGOTIATE',
      'ACP_REVOKE',
      'ACP_SETTLE',
      'ACP_TASK',
    ]);
  });

  it('links escrow txids and carries envelope signatures', () => {
    expect(fixture.activities.some((row) => row.escrowTxid === fixture.deposit)).toBe(true);
    expect(fixture.activities.every((row) => typeof row.details.signature === 'string')).toBe(true);
  });

  it('shows the projected terminal states incl. TIMEOUT after the height sweep', () => {
    const states = new Set(fixture.lifecycles.map((row) => row.state));
    expect([...states].sort()).toEqual(['Revoked', 'Settled', 'Timeout']);
    expect(fixture.lifecycles.some((row) => row.escrowTxid === fixture.timeoutDeposit && row.state === 'Timeout')).toBe(true);
  });

  it('decodes the revoke payload and orders the timeline', () => {
    const revoke = fixture.activities.find(
      (row) => (row.details.message as { type?: string }).type === 'ACP_REVOKE',
    )!;
    const decoded = decodeAcp(revoke.details);
    expect(decoded.type).toBe('ACP_REVOKE');
    expect(decoded.deadlinePassed).toBe(false);
    expect(decoded.signatureB).toMatch(/^[0-9a-f]{128}$/);
    expect(decoded.senderAgentId).toMatch(/^[0-9a-f]{66}$/);
    expect(timelineIndex('acp_settle')).toBeLessThan(timelineIndex('acp_revoke'));
  });
});
