import { createContext, useContext, type JSX } from 'solid-js';
import { ConsoleClient, type ConsoleApi } from './client';
import { defaultConfig } from '../config';

const ApiContext = createContext<ConsoleApi>(new ConsoleClient(defaultConfig));

export function ApiProvider(props: { api: ConsoleApi; children: JSX.Element }) {
  return <ApiContext.Provider value={props.api}>{props.children}</ApiContext.Provider>;
}

export function useApi(): ConsoleApi {
  return useContext(ApiContext);
}
