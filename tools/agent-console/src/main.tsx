import { render } from 'solid-js/web';
import { ApiProvider } from './api/context';
import { ConsoleClient } from './api/client';
import { App } from './App';
import { loadConfig } from './config';
import './styles/app.css';

const root = document.getElementById('root');
if (!root) throw new Error('missing #root');

loadConfig().then((config) => {
  render(
    () => (
      <ApiProvider api={new ConsoleClient(config)}>
        <App />
      </ApiProvider>
    ),
    root,
  );
});
