//! Deterministic escrow summary derived only from displayed records
//! (docs/spec/agent_console.md §3.3). Activity quotes are keyed by the
//! canonical task identity `(agentA, agentB, nonce)` so the negotiate
//! round-trip cannot double-count; lifecycle rows provide state counts.
//! No amount field exists on `LifecycleRow` — an absent quote stays absent.

import { decodeAcp } from './acp_decode';
import type { ActivityRow, LifecycleRow } from './types';

export interface EscrowSummary {
  taskCount: number;
  totalVolume: number;
  quotedTasks: number;
  byState: { state: string; count: number }[];
}

export function escrowSummary(rows: LifecycleRow[], activities: ActivityRow[]): EscrowSummary {
  if (rows.length === 0) {
    return { taskCount: 0, totalVolume: 0, quotedTasks: 0, byState: [] };
  }
  const quotes = new Map<string, number>();
  for (const row of activities) {
    if (row.kind !== 'acp_negotiate') continue;
    const decoded = decodeAcp(row.details);
    if (!decoded.quote || !decoded.agentA || !decoded.agentB || decoded.nonce === null) continue;
    const key = `${decoded.agentA}|${decoded.agentB}|${decoded.nonce}`;
    if (!quotes.has(key)) quotes.set(key, decoded.quote.amountSc);
  }
  let totalVolume = 0;
  for (const key of [...quotes.keys()].sort()) totalVolume += quotes.get(key) ?? 0;

  const counts = new Map<string, number>();
  for (const row of rows) counts.set(row.state, (counts.get(row.state) ?? 0) + 1);
  return {
    taskCount: rows.length,
    totalVolume,
    quotedTasks: quotes.size,
    byState: [...counts.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([state, count]) => ({ state, count })),
  };
}
