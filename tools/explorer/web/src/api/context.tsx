import { createContext, useContext, type JSX } from 'solid-js';
import { ExplorerClient, type ExplorerApi } from './client';
import { defaultConfig } from '../config';

const ApiContext = createContext<ExplorerApi>(new ExplorerClient(defaultConfig));

export function ApiProvider(props: { api: ExplorerApi; children: JSX.Element }) {
  return <ApiContext.Provider value={props.api}>{props.children}</ApiContext.Provider>;
}

export function useApi(): ExplorerApi {
  return useContext(ApiContext);
}
