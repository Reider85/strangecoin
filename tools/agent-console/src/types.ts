export interface ActivityRow {
  id: string;
  height: number;
  seq: number;
  kind: string;
  agentId: string;
  counterparty: string;
  txid: string | null;
  escrowTxid: string | null;
  details: Record<string, unknown>;
}

export interface LifecycleRow {
  agentA: string;
  agentB: string;
  taskHash: string;
  state: string;
  escrowTxid: string | null;
  idBytes: string | null;
  deadlineBlock: number;
  createdHeight: number;
  updatedHeight: number;
}

export interface ActivityFilter {
  agentId?: string;
  counterparty?: string;
  kind?: string;
  fromHeight?: number;
  toHeight?: number;
  limit?: number;
}

export interface LifecycleFilter {
  agentId?: string;
  escrowTxid?: string;
  state?: string;
  fromHeight?: number;
  toHeight?: number;
  limit?: number;
}

export type CatalogEntry = {
  name: string;
  description: string;
  inputSchema?: Record<string, unknown>;
  uri?: string;
};

export interface McpCatalog {
  version: number;
  source: string;
  tools: CatalogEntry[];
  resources: CatalogEntry[];
}
