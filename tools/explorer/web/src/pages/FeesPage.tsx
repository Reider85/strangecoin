import { createResource, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, FeeChart, Field, Gauge, Loading, Notice, Section } from '../components/ui';
import { t } from '../i18n';

export function FeesPage() {
  const api = useApi();
  const [fees] = createResource(() => api.fees());
  const [blocks] = createResource(() => api.blocks(undefined, 1));

  return (
    <div class="page">
      <h1>{t('fee.title')}</h1>

      <Show keyed when={fees.error}>
        {(error) => <ErrorBox message={`${t('state.error')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={fees.loading} fallback={
        <Show keyed when={fees()}>
          {(data) => (
            <>
              <Section title={t('fee.title')}>
                <Show when={!data.active}>
                  <Notice text={t('fee.inactive')} kind="warn" />
                </Show>
                <Show when={data.source === 'reservations'}>
                  <Notice text={t('fee.sourceReservations')} kind="info" />
                </Show>
                <dl class="field-grid">
                  <Field label={t('fee.burnTotal')} value={data.burn_total} />
                  <Field label={t('fee.burned')} value={data.reward_split.burned} />
                  <Field label={t('fee.miner')} value={data.reward_split.miner} />
                  <Field label={t('fee.oldestBlock')} value={data.oldest_block ?? null} />
                </dl>
              </Section>

              <Section title={t('fee.presets')}>
                <dl class="field-grid">
                  <Field label={t('fee.baseFee')} value={data.presets.base_fee_per_gas} />
                  <Field label={t('fee.low')} value={data.active ? data.presets.low : null} />
                  <Field label={t('fee.standard')} value={data.active ? data.presets.standard : null} />
                  <Field label={t('fee.high')} value={data.active ? data.presets.high : null} />
                </dl>
              </Section>

              <Section title={t('fee.rewardSplit')}>
                <FeeChart
                  title={t('fee.rewardSplit')}
                  series={[
                    { label: t('fee.baseFee'), values: data.base_fee_per_gas },
                    { label: t('fee.miner'), values: data.reward.map((row) => row[1] ?? 0) },
                  ]}
                />
              </Section>
            </>
          )}
        </Show>
      }>
        <Loading />
      </Show>

      <Section title={t('block.gasUsed')}>
        <Show keyed when={blocks()?.items[0]} fallback={<Loading />}>
          {(block) => (
            <>
              <Gauge
                label={t('block.gasUsed')}
                value={block.gas_used}
                max={block.gas_limit}
                target={block.gas_target}
              />
              <dl class="field-grid">
                <Field label={t('fee.baseFee')} value={block.base_fee_per_gas} />
                <Field label={t('block.gasSource')} value={block.gas_source} />
              </dl>
            </>
          )}
        </Show>
      </Section>
    </div>
  );
}
