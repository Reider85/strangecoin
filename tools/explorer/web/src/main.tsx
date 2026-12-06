import { render } from 'solid-js/web';
import { ExplorerClient } from './api/client';
import { ApiProvider } from './api/context';
import { App } from './App';
import { loadConfig } from './config';
import './styles/app.css';

const root = document.getElementById('root');
if (!root) throw new Error('missing #root');

loadConfig().then((config) => {
  render(
    () => (
      <ApiProvider api={new ExplorerClient(config)}>
        <App />
      </ApiProvider>
    ),
    root,
  );
});
