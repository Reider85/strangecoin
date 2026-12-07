import { HashRouter, Route } from '@solidjs/router';
import { Layout } from './components/Layout';
import { AcpInspector } from './pages/AcpInspector';
import { Activity } from './pages/Activity';
import { Escrow } from './pages/Escrow';
import { McpCatalog } from './pages/McpCatalog';
import { Playground } from './pages/Playground';

export function App() {
  return (
    <HashRouter root={Layout}>
      <Route path="/" component={Activity} />
      <Route path="/acp" component={AcpInspector} />
      <Route path="/acp/:id" component={AcpInspector} />
      <Route path="/escrow" component={Escrow} />
      <Route path="/playground" component={Playground} />
      <Route path="/mcp" component={McpCatalog} />
    </HashRouter>
  );
}
