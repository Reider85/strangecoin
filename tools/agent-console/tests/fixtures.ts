//! Recorded responses from `tests/agent_console_e2e.rs` (real ACP handler +
//! indexer). Test-only data: production code never imports this file.

import raw from './fixtures/agent_console_e2e.json';
import type { ActivityRow, LifecycleRow } from '../src/types';

export interface ConsoleFixture {
  activities: ActivityRow[];
  lifecycles: LifecycleRow[];
  deposit: string;
  timeoutDeposit: string;
  vectors: {
    secret: string;
    publicKey: string;
    challenge: string;
    challengeSignature: string;
    bearerToken: string;
  };
}

export const fixture = raw as unknown as ConsoleFixture;

export function graphqlResponse(query: string): unknown {
  if (query.includes('escrowLifecycle')) return { data: { escrowLifecycle: fixture.lifecycles } };
  if (query.includes('agentActivity')) return { data: { agentActivity: fixture.activities } };
  return { data: {} };
}

export function rpcResponse(method: string, params: unknown): unknown {
  const values = params as Record<string, unknown>;
  if (method === 'agent_getSession' && !values.challenge_signature) {
    return {
      challenge_id: 'challenge-vector',
      challenge: fixture.vectors.challenge,
      status: 'challenge_issued',
    };
  }
  if (method === 'agent_getSession') {
    return { session_id: 'agent_vector', status: 'opened' };
  }
  if (method === 'agent_getSessionInfo') {
    return { session_id: 'agent_vector', permissions: ['ReadActivity'] };
  }
  if (method === 'agent_closeSession') return { success: true };
  return { method, result: null };
}
