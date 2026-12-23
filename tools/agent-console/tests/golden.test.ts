import { describe, expect, it } from 'vitest';
import { decodeAcp, timelineIndex } from '../src/acp_decode';
import { escrowSummary } from '../src/escrow_volume';
import { fixture } from './fixtures';

describe('recorded e2e responses (zero mocks)', () => {
  it('contains all four handler-verified ACP wire kinds', () => {
    const kinds = new Set(
      fixture.activities
        .map((row) => (row.details.message as { type?: string } | undefined)?.type)
        .filter((type): type is string => type !== undefined),
    );
    expect([...kinds].sort()).toEqual([
      'ACP_NEGOTIATE',
      'ACP_REVOKE',
      'ACP_SETTLE',
      'ACP_TASK',
    ]);
  });

  it('contains the two real mined batch rows with entry counts', () => {
    const batches = fixture.activities.filter((row) => row.kind === 'batch');
    expect(batches).toHaveLength(2);
    expect(batches.every((row) => row.details.entry_count === 1)).toBe(true);
  });

  it('links escrow txids and carries envelope signatures on ACP rows', () => {
    expect(fixture.activities.some((row) => row.escrowTxid === fixture.deposit)).toBe(true);
    const acpRows = fixture.activities.filter((row) => row.kind.startsWith('acp_'));
    expect(acpRows).toHaveLength(9);
    expect(acpRows.every((row) => typeof row.details.signature === 'string')).toBe(true);
  });

  it('shows the projected terminal states incl. TIMEOUT after the height sweep', () => {
    const states = new Set(fixture.lifecycles.map((row) => row.state));
    expect([...states].sort()).toEqual(['Revoked', 'Settled', 'Timeout']);
    expect(fixture.lifecycles.some((row) => row.escrowTxid === fixture.timeoutDeposit && row.state === 'Timeout')).toBe(true);
  });

  it('derives escrow volume and per-state counts from the displayed records', () => {
    const summary = escrowSummary(fixture.lifecycles, fixture.activities);
    expect(summary.taskCount).toBe(3);
    // Two negotiate frames share the same task nonce: one quote, not two.
    expect(summary.quotedTasks).toBe(1);
    expect(summary.totalVolume).toBe(50);
    expect(summary.byState).toEqual([
      { state: 'Revoked', count: 1 },
      { state: 'Settled', count: 1 },
      { state: 'Timeout', count: 1 },
    ]);
  });

  it('reports zero volume with no records and no fabricated quote', () => {
    expect(escrowSummary([], fixture.activities)).toEqual({
      taskCount: 0,
      totalVolume: 0,
      quotedTasks: 0,
      byState: [],
    });
  });

  it('decodes the revoke payload and orders the timeline', () => {
    const revoke = fixture.activities.find(
      (row) => (row.details.message as { type?: string } | undefined)?.type === 'ACP_REVOKE',
    )!;
    const decoded = decodeAcp(revoke.details);
    expect(decoded.type).toBe('ACP_REVOKE');
    expect(decoded.deadlinePassed).toBe(false);
    expect(decoded.signatureB).toMatch(/^[0-9a-f]{128}$/);
    expect(decoded.senderAgentId).toMatch(/^[0-9a-f]{66}$/);
    expect(timelineIndex('acp_settle')).toBeLessThan(timelineIndex('acp_revoke'));
  });

  it('decodes the real ACP_NEGOTIATE fee_quote for the escrow inspector', () => {
    const negotiate = fixture.activities.find(
      (row) => (row.details.message as { quote?: { fee_quote?: unknown } } | undefined)?.quote?.fee_quote,
    );
    expect(negotiate).toBeDefined();
    const decoded = decodeAcp(negotiate!.details);
    expect(decoded.feeQuote).toMatchObject({
      gasUnits: 21_000,
      baseFeePerGas: 512,
      suggestedTipPerGas: 4,
      escrowCostSc: '10752000',
    });
    expect(decoded.feeQuote!.deadlineHeight).toBeGreaterThan(decoded.feeQuote!.height);
  });
});
