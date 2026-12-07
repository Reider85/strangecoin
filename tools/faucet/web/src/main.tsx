import { render } from 'solid-js/web';
import { AppProvider } from './app-context';
import { FaucetClient } from './api/client';
import { App } from './App';
import { loadConfig } from './config';
import './styles/app.css';

const root = document.getElementById('root');
if (!root) throw new Error('missing #root');

loadConfig().then((config) => {
  render(
    () => (
      <AppProvider api={new FaucetClient(config)} config={config}>
        <App />
      </AppProvider>
    ),
    root,
  );
});
