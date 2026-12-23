import { A, useParams } from '@solidjs/router';
import { createResource, For, Show } from 'solid-js';
import { eventsForTx } from '../api/client';
import { useApi } from '../api/context';
import { ErrorBox, Field, Loading, Mono, Notice, Section, Skeleton, StatusBadge, Unavailable } from '../components/ui';
import { t } from '../i18n';

export function TxPage() {
  const api = useApi();
  const params = useParams<{ txid: string }>();
  const [detail] = createResource(() => params.txid, (txid) => api.tx(txid));
  const [events] = createResource(
    () => detail() && !detail.loading ? detail() : null,
    async (data) => (data ? eventsForTx((await api.events({ limit: 100 })).items, data.txid) : []),
  );
  const [witness] = createResource(
    () => (api.rpcAvailable() && detail()?.height !== null && detail()?.height !== undefined ? detail()!.height : null),
    (height) => api.witness(height as number),
  );

  return (
    <div class="page">
      <h1>{t('tx.title')} <Mono value={params.txid} /></h1>

      <Show keyed when={detail.error}>
        {(error) => <ErrorBox message={`${t('tx.notFound')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={detail.loading} fallback={
        <Show keyed when={detail()}>
          {(data) => (
            <>
              <Section title={t('tx.title')}>
                <dl class="field-grid">
                  <Field label={t('tx.txid')} value={<Mono value={data.txid} />} mono />
                  <Field label={t('tx.kind')} value={data.kind} />
                  <Field label={t('tx.status')} value={<StatusBadge status={data.receipt?.status ?? 'pending'} />} />
                  <Field label={t('tx.block')} value={data.height ?? t('tx.pending')} />
                  <Field label={t('tx.index')} value={data.index} />
                  <Field label={t('tx.from')} value={<Mono value={data.from} />} mono />
                  <Field label={t('tx.to')} value={data.to ? <Mono value={data.to as string} /> : null} mono />
                  <Field label={t('tx.value')} value={data.value} />
                  <Field label={t('tx.nonce')} value={data.nonce} />
                  <Field label={t('tx.gasLimit')} value={data.gas_limit} />
                  <Field label={t('tx.input')} value={<Mono value={data.input || '0x'} />} mono />
                  <Show when={data.sponsor?.sponsored}>
                    <Field label={t('tx.sponsor')} value={<A href={`/paymaster/${encodeURIComponent(data.sponsor!.paymaster ?? '')}`}>{data.sponsor!.paymaster}</A>} />
                  </Show>
                </dl>
              </Section>

              <Section title={t('tx.receipt')}>
                <Show keyed when={data.receipt && data.receipt_available} fallback={
                  <div>
                    <Unavailable />
                    <Notice text={t('tx.receiptUnavailable')} kind="warn" />
                  </div>
                }>
                  <dl class="field-grid">
                    <Field label={t('tx.status')} value={<StatusBadge status={data.receipt!.status} />} />
                    <Field label={t('tx.gasUsed')} value={data.receipt!.gas_used} />
                    <Field label="log_count" value={data.receipt!.log_count} />
                    <Field label={t('tx.feeEffective')} value={data.fee_breakdown.available ? data.fee_breakdown.effective_gas_price : null} />
                    <Field label={t('tx.feeBurned')} value={data.fee_breakdown.available ? data.fee_breakdown.burned_fee : null} />
                    <Field label={t('tx.feeTip')} value={data.fee_breakdown.available ? data.fee_breakdown.miner_tip : null} />
                  </dl>
                </Show>
              </Section>

              <Section title={t('tx.events')} aside={<Notice text={t('tx.eventsTipOnly')} kind="warn" />}>
                <Show keyed when={events.loading} fallback={
                  <Show keyed when={events() && events()!.length > 0} fallback={<p class="empty">{t('state.empty')}</p>}>
                    <ul class="event-list">
                      <For each={events()}>
                        {(event) => (
                          <li>
                            <Mono value={event.address} />
                            <For each={event.topics}>{(topic) => <Mono value={topic} />}</For>
                            <span>{event.data}</span>
                          </li>
                        )}
                      </For>
                    </ul>
                  </Show>
                }>
                  <Loading />
                </Show>
              </Section>

              <Section title={t('tx.witness')}>
                <Show keyed when={api.rpcAvailable()} fallback={<Unavailable hint={t('tx.witnessUnavailable')} />}>
                  <Show keyed when={witness.error}>
                    {(error) => <ErrorBox message={(error as Error).message} />}
                  </Show>
                  <Show keyed when={witness.loading} fallback={
                    <Show keyed when={witness()} fallback={<Unavailable hint={t('tx.witnessUnavailable')} />}>
                      {(proof) => (
                        <dl class="field-grid">
                          <Field label={t('tx.witnessHeight')} value={proof.height} />
                          <Field label={t('tx.witnessFormat')} value={proof.formatVersion} />
                          <Field label={t('tx.copyRaw')} value={<Mono value={`${proof.witness.slice(0, 66)}…`} />} mono />
                        </dl>
                      )}
                    </Show>
                  }>
                    <Loading />
                  </Show>
                </Show>
              </Section>
            </>
          )}
        </Show>
      }>
        <Skeleton rows={8} />
      </Show>
    </div>
  );
}
