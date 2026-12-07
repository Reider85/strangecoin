import { createContext, useContext, type JSX } from 'solid-js';
import type { FaucetAppConfig } from './config';
import type { FaucetApi } from './api/client';

export interface AppContextValue {
  api: FaucetApi;
  config: FaucetAppConfig;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider(props: AppContextValue & { children: JSX.Element }) {
  return (
    <AppContext.Provider value={{ api: props.api, config: props.config }}>
      {props.children}
    </AppContext.Provider>
  );
}

export function useApp(): AppContextValue {
  const value = useContext(AppContext);
  if (!value) throw new Error('AppProvider is required');
  return value;
}
