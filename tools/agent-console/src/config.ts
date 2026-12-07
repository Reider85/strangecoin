import { loadConfig as loadSharedConfig } from '../../web-kit/ts/config';

export interface ConsoleConfig {
  graphqlUrl: string | null;
  agentRpcUrl: string | null;
  explorerApiBaseUrl: string | null;
  mcpHttpUrl: string | null;
}

export const defaultConfig: ConsoleConfig = {
  graphqlUrl: import.meta.env.VITE_GRAPHQL_URL || null,
  agentRpcUrl: import.meta.env.VITE_AGENT_RPC_URL || null,
  explorerApiBaseUrl: import.meta.env.VITE_EXPLORER_API_URL || null,
  mcpHttpUrl: import.meta.env.VITE_MCP_HTTP_URL || null,
};

export async function loadConfig(): Promise<ConsoleConfig> {
  return loadSharedConfig<ConsoleConfig>('agent-console-config.json', defaultConfig);
}
