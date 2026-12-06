export interface AppConfig {
  apiBaseUrl: string;
  rpcUrl: string | null;
}

export const defaultConfig: AppConfig = {
  apiBaseUrl: import.meta.env.VITE_EXPLORER_API_URL ?? '',
  rpcUrl: import.meta.env.VITE_RPC_URL || null,
};

export async function loadConfig(): Promise<AppConfig> {
  const config = { ...defaultConfig };
  try {
    const response = await fetch('explorer-config.json', { cache: 'no-store' });
    if (response.ok) {
      const override = (await response.json()) as Partial<AppConfig>;
      if (typeof override.apiBaseUrl === 'string') config.apiBaseUrl = override.apiBaseUrl;
      if (typeof override.rpcUrl === 'string' && override.rpcUrl.length > 0) {
        config.rpcUrl = override.rpcUrl;
      } else if (override.rpcUrl === null) {
        config.rpcUrl = null;
      }
    }
  } catch {
    // The static build works without a sidecar; built-in values remain in force.
  }
  return config;
}
