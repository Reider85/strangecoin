import { cleanup, fireEvent, render, screen, waitFor } from '@solidjs/testing-library';
import { afterEach, describe, expect, it } from 'vitest';
import { FaucetPage } from '../src/pages/FaucetPage';
import { ADDRESS, config, failingApi, fixtureApi, TXID } from './fixtures';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

describe('faucet page smoke', () => {
  it('loads status, funds an address and links the txid to the explorer', async () => {
    render(() => <FaucetPage api={fixtureApi()} config={config} />);

    await waitFor(() => expect(screen.getByText(/regtest\/devnet/)).toBeTruthy());
    fireEvent.input(screen.getByLabelText('Recipient address'), { target: { value: ADDRESS } });
    fireEvent.click(screen.getByRole('button', { name: 'Request test coins' }));

    await waitFor(() => expect(screen.getByText(TXID)).toBeTruthy());
    const link = screen.getByTestId('explorer-link') as HTMLAnchorElement;
    expect(link.getAttribute('href')).toBe(`/explorer/#/tx/${TXID}`);
    expect(screen.getByText(/Pending/)).toBeTruthy();
  });

  it('renders rate-limit failures as human text, never raw JSON', async () => {
    render(() => <FaucetPage api={failingApi('rate_limited', 86400, 'address')} config={config} />);

    await waitFor(() => expect(screen.getByText(/regtest\/devnet/)).toBeTruthy());
    fireEvent.input(screen.getByLabelText('Recipient address'), { target: { value: ADDRESS } });
    fireEvent.click(screen.getByRole('button', { name: 'Request test coins' }));

    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Daily limit reached'));
    expect(screen.getByRole('alert').textContent).not.toContain('retry_after_sec');
  });

  it('disables submit when the faucet balance is low', async () => {
    const api = fixtureApi({ status: async () => ({ ...(await fixtureApi().status()), funds_available: false }) });
    render(() => <FaucetPage api={api} config={config} />);
    await waitFor(() => expect((screen.getByRole('button', { name: 'Request test coins' }) as HTMLButtonElement).disabled).toBe(true));
  });
});
