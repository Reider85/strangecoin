import { canonicalJson, SdkError } from './rpc.js';

export type AcpKind = 'ACP_NEGOTIATE' | 'ACP_TASK' | 'ACP_SETTLE' | 'ACP_REVOKE';

export interface AcpEnvelopeJson {
  type: AcpKind;
  agent_id_a: string;
  agent_id_b: string;
  agent_nonce: number;
  task_spec?: unknown;
  [key: string]: unknown;
}

/**
 * ACP helpers for browser/TypeScript agents. Signing and delivery live in the
 * agent's own node: direct Noise P2P is impossible from a browser, and the
 * `agent_acpSend` relay RPC arrives in AI-P09. Both cases fail closed with a
 * typed error — never a silently dropped task.
 */
export class AcpClient {
  constructor(private readonly agentId: string) {}

  static negotiateMessage(
    agentA: string,
    agentB: string,
    nonce: number,
    taskSpec: unknown,
  ): AcpEnvelopeJson {
    return {
      type: 'ACP_NEGOTIATE',
      agent_id_a: agentA,
      agent_id_b: agentB,
      agent_nonce: nonce,
      task_spec: taskSpec,
    };
  }

  /** Canonical bytes the Rust/node signer must sign (single source of truth). */
  static signingBytes(message: AcpEnvelopeJson, senderAgentId: string): string {
    return canonicalJson({ message, sender_agent_id: senderAgentId });
  }

  async relaySend(_frame: Uint8Array): Promise<never> {
    throw new SdkError('AcpRelayUnavailable', 'agent_acpSend node RPC arrives in AI-P09');
  }

  agentIdHex(): string {
    return this.agentId;
  }
}
