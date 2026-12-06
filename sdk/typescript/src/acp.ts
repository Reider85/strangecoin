import { canonicalJson, RpcClient, SdkError } from './rpc.js';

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
  * agent's own node: direct Noise P2P is impossible from a browser, so frames
  * are relayed through `agent_acpSend` on the agent's trusted local node.
  * Without an injected RPC/session token the client fails closed.
  */
export class AcpClient {
  constructor(
    private readonly agentId: string,
    private readonly rpc?: RpcClient,
    private readonly sessionToken?: string,
  ) {}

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

  async relaySend(frame: Uint8Array): Promise<unknown> {
    if (!this.rpc || !this.sessionToken) {
      throw new SdkError('AcpRelayUnavailable', 'inject RpcClient and a session token');
    }
    const hex = Array.from(frame, (byte) => byte.toString(16).padStart(2, '0')).join('');
    return this.rpc.agentCall('agent_acpSend', [{ frame: hex }], this.sessionToken);
  }

  agentIdHex(): string {
    return this.agentId;
  }
}
