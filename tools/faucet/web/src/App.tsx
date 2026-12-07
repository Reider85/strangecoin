import { HashRouter, Route } from '@solidjs/router';
import { useApp } from './app-context';
import { Layout } from './components/Layout';
import { FaucetPage } from './pages/FaucetPage';

function FaucetRoute() {
  const app = useApp();
  return <FaucetPage api={app.api} config={app.config} />;
}

export function App() {
  return (
    <HashRouter root={Layout}>
      <Route path="/" component={FaucetRoute} />
    </HashRouter>
  );
}
