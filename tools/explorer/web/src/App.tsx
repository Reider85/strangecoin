import { HashRouter, Route } from '@solidjs/router';
import { Layout } from './components/Layout';
import { AddressPage } from './pages/AddressPage';
import { BlockPage } from './pages/BlockPage';
import { ContractPage } from './pages/ContractPage';
import { FeesPage } from './pages/FeesPage';
import { Overview } from './pages/Overview';
import { PaymasterPage } from './pages/PaymasterPage';
import { SearchPage } from './pages/SearchPage';
import { UserOpPage } from './pages/UserOpPage';
import { UserOpsPage } from './pages/UserOpsPage';
import { TxPage } from './pages/TxPage';

export function App() {
  return (
    <HashRouter root={Layout}>
      <Route path="/" component={Overview} />
      <Route path="/fees" component={FeesPage} />
      <Route path="/userops" component={UserOpsPage} />
      <Route path="/userop/:hash" component={UserOpPage} />
      <Route path="/paymaster/:address" component={PaymasterPage} />
      <Route path="/block/:selector" component={BlockPage} />
      <Route path="/tx/:txid" component={TxPage} />
      <Route path="/address/:address" component={AddressPage} />
      <Route path="/contract/:address" component={ContractPage} />
      <Route path="/search" component={SearchPage} />
    </HashRouter>
  );
}
