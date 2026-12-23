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
  feeQuote: {
    gasUnits: number;
    baseFeePerGas: number;
    suggestedTipPerGas: number;
    escrowCostSc: string;
    height: number;
    deadlineHeight: number;
    sponsorVerdict: string | null;
  } | null;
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
  const feeQuote = (quote?.fee_quote && typeof quote.fee_quote === 'object'
    ? quote.fee_quote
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
    feeQuote: feeQuote
      ? {
          gasUnits: num(feeQuote.gas_units) ?? 0,
          baseFeePerGas: num(feeQuote.base_fee_per_gas) ?? 0,
          suggestedTipPerGas: num(feeQuote.suggested_tip_per_gas) ?? 0,
          escrowCostSc: str(feeQuote.escrow_cost_sc) ?? '0',
          height: num(feeQuote.height) ?? 0,
          deadlineHeight: num(feeQuote.deadline_height) ?? 0,
          sponsorVerdict: str(feeQuote.sponsor_verdict),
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
