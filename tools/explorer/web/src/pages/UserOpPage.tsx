import { A, useParams } from '@solidjs/router';
import { createResource, For, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, Field, Loading, Mono, Notice, Section, Unavailable } from '../components/ui';

import { t } from '../i18n';
import { stateLabel } from './UserOpsPage';

export function UserOpPage() {
  const params = useParams();
  const api = useApi();
  const [data] = createResource(() => params.hash, (hash) => api.userop(hash));

  return (
    <div class="page">
      <h1>{t('userop.title')}</h1>
      <Show keyed when={data.error}>
        {(error) => <ErrorBox message={`${t('state.error')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={data.loading} fallback={
        <Show keyed when={data()}>
          {(detail) => (
            <>
              <Section title={t('userop.title')}>
                <dl class="field-grid">
                  <Field label={t('userops.colHash')} value={detail.hash} />
                  <Field label={t('userop.sponsor')} value={detail.sponsor?.paymaster ?? null} />
                  <Field
                    label={t('userop.receiptUnavailable')}
                    value={detail.receipt ? detail.receipt.status : null}
                  />
                </dl>
                <Show when={!detail.historical_available}>
                  <Notice text={t('userops.sourcePool')} kind="info" />
                </Show>
              </Section>

              <Section title={t('userop.lifecycle')}>
                <Show keyed when={detail.lifecycle.length} fallback={<p>{t('userops.empty')}</p>}>
                  <div class="table-wrap">
                    <table aria-label={t('userop.lifecycle')}>
                      <thead>
                        <tr>
                          <th scope="col">{t('userops.colState')}</th>
                          <th scope="col">{t('userops.colHeight')}</th>
                          <th scope="col">{t('userops.colSponsor')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        <For each={detail.lifecycle}>
                          {(row) => (
                            <tr>
                              <td><span class="status-badge" data-state={row.state}>{stateLabel(row.state)}</span></td>
                              <td class="numeric">{row.height}</td>
                              <td>
                                <Show when={row.sponsor} fallback={<span class="muted">—</span>}>
                                  {(sponsor) => <A href={`/paymaster/${encodeURIComponent(sponsor())}`}>{sponsor()}</A>}
                                </Show>
                              </td>
                            </tr>
                          )}
                        </For>
                      </tbody>
                    </table>
                  </div>
                </Show>
              </Section>

              <Section title={t('userop.pool')}>
                <Show when={detail.pool} fallback={<Unavailable />}>
                  {(pool) => (
                    <dl class="field-grid">
                      <Field label={t('tx.from')} value={pool().sender} />
                      <Field label={t('tx.nonce')} value={pool().nonce} />
                      <Field label={t('fee.baseFee')} value={pool().max_fee_per_gas} />
                      <Field label={t('tx.feeTip')} value={pool().max_priority_fee_per_gas} />
                    </dl>
                  )}
                </Show>
                <Show when={detail.sponsor?.op_hash}>
                  {(opHash) => <Mono value={opHash()} />}
                </Show>
              </Section>
            </>
          )}
        </Show>
      }>
        <Loading />
      </Show>
    </div>
  );
}
