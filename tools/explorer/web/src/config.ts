import { loadConfig as loadSharedConfig } from '../../../web-kit/ts/config';

export interface AppConfig {
  apiBaseUrl: string;
  rpcUrl: string | null;
}

export const defaultConfig: AppConfig = {
  apiBaseUrl: import.meta.env.VITE_EXPLORER_API_URL ?? '',
  rpcUrl: import.meta.env.VITE_RPC_URL || null,
};

export async function loadConfig(): Promise<AppConfig> {
  return loadSharedConfig<AppConfig>('explorer-config.json', defaultConfig);
}
