import { createSignal, onMount, Show } from 'solid-js';
import { FaucetFailure, type FaucetApi } from '../api/client';
import { humanMessage } from '../api/messages';
import { CaptchaWidget } from '../components/CaptchaWidget';
import type { FaucetAppConfig } from '../config';
import { t } from '../i18n';
import type { FaucetStatus, FundSuccess } from '../types';
import { createUi } from '../../../../web-kit/ts/ui';

export interface FaucetPageProps {
  api: FaucetApi;
  config: FaucetAppConfig;
  captchaAcquire?: () => Promise<string>;
}

export function FaucetPage(props: FaucetPageProps) {
  const { Section, Field, Notice, Loading, ErrorBox, Mono } = createUi(t);
  const [status, setStatus] = createSignal<FaucetStatus | null>(null);
  const [statusError, setStatusError] = createSignal<string | null>(null);
  const [address, setAddress] = createSignal('');
  const [token, setToken] = createSignal<string | null>(null);
  const [result, setResult] = createSignal<FundSuccess | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);

  onMount(() => {
    props.api
      .status()
      .then(setStatus)
      .catch((cause: unknown) =>
        setStatusError(
          cause instanceof FaucetFailure ? humanMessage(t, cause) : t('error.network'),
        ),
      );
  });

  function expectedPrefix(): string {
    return status()?.chain_id === 2 ? 'tsc1' : 'rsc1';
  }

  function addressError(): string | null {
    const value = address().trim();
    if (value.length === 0) return t('error.invalidLocal');
    if (!value.startsWith(expectedPrefix()) || value.length < 40 || value.length > 90) {
      return t('error.invalidLocal');
    }
    return null;
  }

  function explorerLink(txid: string): string {
    const base = props.config.explorerUrl.replace(/\/$/, '');
    return `${base}/#/tx/${encodeURIComponent(txid)}`;
  }

  async function submit(event: Event): Promise<void> {
    event.preventDefault();
    setError(null);
    setResult(null);
    const invalid = addressError();
    if (invalid) {
      setError(invalid);
      return;
    }
    if (status()?.captcha_required && !props.config.captchaSiteKey) {
      setError(t('captcha.unavailable'));
      return;
    }
    setBusy(true);
    try {
      setResult(await props.api.fund(address().trim(), token()));
    } catch (cause: unknown) {
      setError(cause instanceof FaucetFailure ? humanMessage(t, cause) : t('error.network'));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="page">
      <h1>{t('form.title')}</h1>
      <p class="muted">{t('form.description')}</p>

      <Section title={t('status.title')}>
        <Show when={statusError()}>{(message) => <ErrorBox message={message()} />}</Show>
        <Show when={status()} fallback={<Show when={!statusError()}><Loading /></Show>}>
          {(current) => (
            <>
              <dl class="field-grid">
                <Field label={t('label.network')} value={t('status.network', { network: current().network, chain: String(current().chain_id) })} />
                <Field label={t('label.balance')} value={t('status.balance', { balance: String(current().balance), minimum: String(current().min_balance) })} />
                <Field label={t('label.amount')} value={String(current().amount_per_request)} />
                <Field label={t('label.faucetAddress')} value={current().address} mono />
                <Field label={t('label.utcDay')} value={String(current().utc_day)} />
              </dl>
              <Notice text={t('status.limitInfo', { perIp: String(current().requests_per_ip_per_day), perAddress: String(current().requests_per_address_per_day) })} />
              <Notice text={t('status.clockScope')} kind="warn" />
              <Show when={current().fee_sponsorship?.sponsored}>
                <Notice text={t('status.feeSponsored')} kind="info" />
              </Show>
              <Show when={current().fee_sponsorship}>
                <p class="muted">
                  {current().fee_sponsorship!.available
                    ? current().fee_sponsorship!.fee_market_active
                      ? `${t('status.feeActive')} · ${t('status.feeGasPrice')}: ${current().fee_sponsorship!.gas_price_per_gas}`
                      : t('status.feeInactive')
                    : t('status.feeUnavailable')}
                </p>
              </Show>
              <Notice
                text={current().funds_available ? t('status.ready') : t('status.low')}
                kind={current().funds_available ? 'info' : 'warn'}
              />
              <p class="muted">{current().clock_scope}</p>
            </>
          )}
        </Show>
      </Section>

      <Section title={t('form.title')}>
        <form class="faucet-form" onSubmit={submit} aria-label={t('form.title')}>
          <label for="faucet-address">{t('form.addressLabel')}</label>
          <input
            id="faucet-address"
            type="text"
            inputmode="text"
            autocomplete="off"
            spellcheck={false}
            maxlength={90}
            placeholder={t('form.placeholder')}
            aria-describedby="faucet-address-hint"
            value={address()}
            onInput={(event) => setAddress(event.currentTarget.value)}
          />
          <p id="faucet-address-hint" class="muted">{t('form.hint')}</p>
          <CaptchaWidget
            required={status()?.captcha_required ?? false}
            provider={props.config.captchaProvider}
            siteKey={props.config.captchaSiteKey}
            token={token()}
            onToken={setToken}
            acquire={props.captchaAcquire}
          />
          <button
            type="submit"
            disabled={busy() || !(status()?.funds_available ?? false) || addressError() !== null}
          >
            {busy() ? t('action.submitting') : t('action.submit')}
          </button>
        </form>
        <Show when={error()}>{(message) => <ErrorBox message={message()} />}</Show>
      </Section>

      <Show when={result()}>
        {(sent) => (
          <Section title={t('result.title')}>
            <dl class="field-grid">
              <Field label={t('result.txid')} value={<Mono value={sent().txid} />} />
              <Field label={t('result.amount')} value={String(sent().amount)} />
              <Field label={t('result.network')} value={String(sent().chain_id)} />
              <Field label={t('label.scope.address')} value={sent().address} mono />
            </dl>
            <Notice text={t('result.pending')} kind="warn" />
            <p><a href={explorerLink(sent().txid)} data-testid="explorer-link">{t('result.explorerLink')}</a></p>
          </Section>
        )}
      </Show>
    </div>
  );
}
