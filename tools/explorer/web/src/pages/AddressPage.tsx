import { useParams } from '@solidjs/router';
import { createResource, Show } from 'solid-js';
import { useApi } from '../api/context';
import { TxTable } from '../components/Tables';
import { ErrorBox, Field, Loading, Mono, Notice, Section, Skeleton, Unavailable } from '../components/ui';
import { t } from '../i18n';

export function AddressPage() {
  const api = useApi();
  const params = useParams<{ address: string }>();
  const [data] = createResource(() => params.address, (address) => api.address(address));

  return (
    <div class="page">
      <h1>{t('address.title')} <Mono value={params.address} /></h1>

      <Show keyed when={data.error}>
        {(error) => <ErrorBox message={(error as Error).message} />}
      </Show>
      <Show keyed when={data.loading} fallback={
        <Show keyed when={data()}>
          {(info) => (
            <>
              <Section title={t('address.title')}>
                <dl class="field-grid">
                  <Field label={t('address.address')} value={<Mono value={info.address} />} mono />
                  <Field label={t('address.balance')} value={info.balance} />
                  <Field label={t('address.nonce')} value={info.nonce} />
                  <Field label={t('overview.chainId')} value={info.chain_id} />
                  <Field label={t('address.accountType')} value={t(`address.${info.account_type}`)} />
                </dl>
                <Show keyed when={!info.address_index_available}>
                  <Unavailable hint={t('address.indexUnavailable')} />
                </Show>
                <Notice text={t('address.scanNotice', { count: String(info.scan.max_blocks) })} kind="warn" />
              </Section>

              <Section title={t('address.history')} aside={<span class="muted">{t('address.txCount')}: {info.txs.length}</span>}>
                <Show keyed when={info.txs.length > 0} fallback={<p class="empty">{t('state.empty')}</p>}>
                  <TxTable items={info.txs} showHeight />
                </Show>
              </Section>
            </>
          )}
        </Show>
      }>
        <Skeleton rows={6} />
      </Show>
    </div>
  );
}
