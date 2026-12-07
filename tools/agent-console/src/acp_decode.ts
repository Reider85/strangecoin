//! Client-side decoder for the handler-verified ACP envelope stored in
//! `ActivityGql.details` (ADR-0024 Amendment C). Pure function: same JSON →
//! same view model. No raw pasted frame is ever labelled "accepted".

export interface AcpDecoded {
  type: string;
  agentA: string | null;
  agentB: string | null;
  nonce: number | null;
  taskSpec: unknown;
  quote: { amountSc: number; deadlineBlocks: number } | null;
  escrowTxid: string | null;
  deadlineBlock: number | null;
  signatureA: string | null;
  signatureB: string | null;
  deadlinePassed: boolean | null;
  senderAgentId: string | null;
  envelopeSignature: string | null;
}

function str(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

function num(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

export function decodeAcp(details: Record<string, unknown>): AcpDecoded {
  const message = (details.message && typeof details.message === 'object'
    ? details.message
    : {}) as Record<string, unknown>;
  const quote = (message.quote && typeof message.quote === 'object'
    ? message.quote
    : null) as Record<string, unknown> | null;
  return {
    type: str(message.type) ?? 'UNKNOWN',
    agentA: str(message.agent_id_a),
    agentB: str(message.agent_id_b),
    nonce: num(message.agent_nonce),
    taskSpec: message.task_spec ?? null,
    quote: quote
      ? {
          amountSc: num(quote.amount_sc) ?? 0,
          deadlineBlocks: num(quote.deadline_blocks) ?? 0,
        }
      : null,
    escrowTxid: str(message.escrow_txid),
    deadlineBlock: num(message.deadline_block),
    signatureA:
      str(message.settle_signature_a) ?? str(message.revoke_signature_a) ?? null,
    signatureB:
      str(message.settle_signature_b) ?? str(message.revoke_signature_b) ?? null,
    deadlinePassed:
      typeof message.deadline_passed === 'boolean' ? message.deadline_passed : null,
    senderAgentId: str(details.sender_agent_id),
    envelopeSignature: str(details.signature),
  };
}

export const ACP_KINDS = ['acp_negotiate', 'acp_task', 'acp_settle', 'acp_revoke'] as const;

export function timelineIndex(kind: string): number {
  const index = ACP_KINDS.indexOf(kind as (typeof ACP_KINDS)[number]);
  return index < 0 ? 99 : index;
}
