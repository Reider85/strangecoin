import { useParams } from '@solidjs/router';
import { createEffect, createResource, createSignal, Show } from 'solid-js';
import { ApiFailure } from '../api/client';
import { useApi } from '../api/context';
import { TxTable } from '../components/Tables';
import { ErrorBox, Field, Loading, Mono, Pagination, Section, Skeleton } from '../components/ui';
import { t } from '../i18n';
import type { BlockSummary } from '../types';

export function BlockPage() {
  const api = useApi();
  const params = useParams<{ selector: string }>();
  const [cursor, setCursor] = createSignal<number | undefined>(undefined);
  const previous: number[] = [];

  createEffect(() => {
    params.selector;
    previous.length = 0;
    setCursor(undefined);
  });

  async function resolve(selector: string): Promise<BlockSummary> {
    let height: number;
    if (/^\d+$/.test(selector)) {
      height = Number(selector);
    } else {
      const hit = (await api.search(selector)).hit;
      if (hit?.kind !== 'block' || hit.height === null) {
        throw new ApiFailure('not_found', t('block.notFound'), 404);
      }
      height = hit.height;
    }
    const page = await api.blocks(height, 1);
    const found = page.items.find((item) => item.height === height);
    if (!found) throw new ApiFailure('not_found', t('block.notFound'), 404);
    return found;
  }

  const [summary] = createResource(() => params.selector, resolve);
  const [txs] = createResource(
    () => [params.selector, cursor()] as const,
    ([selector, value]) => api.blockTxs(selector, value, 20),
  );

  function next() {
    const value = txs()?.next_cursor;
    if (value !== null && value !== undefined) {
      previous.push(cursor() ?? 0);
      setCursor(Number(value));
    }
  }

  function prev() {
    const value = previous.pop();
    if (value !== undefined) setCursor(value);
  }

  return (
    <div class="page">
      <h1>{t('block.title')} <Mono value={params.selector} /></h1>

      <Show keyed when={summary.error}>
        {(error) => <ErrorBox message={(error as Error).message} />}
      </Show>
      <Show keyed when={summary.loading} fallback={
        <Show keyed when={summary()}>
          {(data) => (
            <Section title={t('block.title')}>
              <dl class="field-grid">
                <Field label={t('block.height')} value={data.height} />
                <Field label={t('block.hash')} value={<Mono value={data.hash} />} mono />
                <Field label={t('block.parent')} value={<Mono value={data.parent_hash} />} mono />
                <Field label={t('block.timestamp')} value={data.timestamp} />
                <Field label={t('block.txCount')} value={data.tx_count} />
                <Field label={t('block.stateRoot')} value={<Mono value={data.state_root} />} mono />
                <Field label={t('block.transactionsRoot')} value={<Mono value={data.transactions_root} />} mono />
                <Field label={t('block.size')} value={data.size} />
                <Field label={t('block.gasUsed')} value={data.gas_used} />
                <Field label={t('block.gasTarget')} value={data.gas_target} />
                <Field label={t('fee.baseFee')} value={data.base_fee_per_gas} />
                <Field label={t('block.gasSource')} value={data.gas_source} />
                <Field label={t('block.witness')} value={t('block.witnessHint')} />
              </dl>
            </Section>
          )}
        </Show>
      }>
        <Skeleton rows={6} />
      </Show>

      <Section title={t('block.txs')} aside={
        <div class="block-nav">
          <button type="button" onClick={prev} disabled={previous.length === 0}>{t('block.prevBlock')}</button>
          <button type="button" onClick={() => setCursor(undefined)}>{t('action.refresh')}</button>
        </div>
      }>
        <Show keyed when={txs.error}>
          {(error) => <ErrorBox message={(error as Error).message} />}
        </Show>
        <Show keyed when={txs.loading} fallback={
          <Show keyed when={txs() && txs()!.items.length > 0} fallback={<p class="empty">{t('state.empty')}</p>}>
            <TxTable items={txs()!.items} />
            <Pagination
              nextCursor={txs()!.next_cursor}
              hasPrev={previous.length > 0}
              onPrev={prev}
              onNext={next}
            />
          </Show>
        }>
          <Loading />
        </Show>
      </Section>
    </div>
  );
}
