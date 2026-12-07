import { loadConfig as loadSharedConfig } from '../../../web-kit/ts/config';

export interface FaucetAppConfig {
  faucetBaseUrl: string;
  explorerUrl: string;
  captchaProvider: string | null;
  captchaSiteKey: string | null;
}

export const defaultConfig: FaucetAppConfig = {
  faucetBaseUrl: import.meta.env.VITE_FAUCET_API_URL ?? '',
  explorerUrl: import.meta.env.VITE_EXPLORER_URL || '/explorer/',
  captchaProvider: null,
  captchaSiteKey: null,
};

export async function loadConfig(): Promise<FaucetAppConfig> {
  return loadSharedConfig<FaucetAppConfig>('faucet-config.json', defaultConfig);
}
