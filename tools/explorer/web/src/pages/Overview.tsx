import { createResource, Show } from 'solid-js';
import { useApi } from '../api/context';
import { BlockTable } from '../components/Tables';
import { Empty, ErrorBox, Field, Loading, Mono, Notice, Section, Skeleton, Unavailable } from '../components/ui';
import { t } from '../i18n';

export function Overview() {
  const api = useApi();
  const [health] = createResource(() => api.health());
  const [blocks] = createResource(() => api.blocks(undefined, 10));
  const [tip] = createResource(() => api.tip());

  return (
    <div class="page">
      <h1>{t('overview.title')}</h1>

      <Show keyed when={health.error}>
        {(error) => <ErrorBox message={`${t('state.error')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={health.loading}>
        <Loading />
      </Show>

      <Show keyed when={health()}>
        {(data) => (
          <Section title={t('overview.title')}>
            <dl class="field-grid">
              <Field label={t('health.status')} value={data.status === 'healthy' ? t('health.healthy') : t('health.unhealthy')} />
              <Field label={t('overview.chainId')} value={data.chain_id} />
              <Field label={t('overview.tip')} value={data.tip ?? t('state.empty')} />
              <Field label={t('health.version')} value={data.version} />
              <Field label={t('overview.difficulty')} value={null} />
              <Field label={t('overview.emission')} value={null} />
              <Field label={t('overview.peers')} value={null} />
            </dl>
            <Notice text={t('state.unavailableHint')} kind="warn" />
          </Section>
        )}
      </Show>

      <Section title={t('overview.rpcStatus')}>
        <Show keyed when={api.rpcAvailable()} fallback={<Unavailable hint={t('overview.rpcOffline')} />}>
          <Show keyed when={tip.error}>
            {(error) => <ErrorBox message={(error as Error).message} />}
          </Show>
          <Show keyed when={tip()} fallback={<Loading />}>
            {(data) => (
              <dl class="field-grid">
                <Field label={t('overview.height')} value={data.height} />
                <Field label={t('block.hash')} value={<Mono value={data.hash} />} mono />
                <Field label={t('block.stateRoot')} value={data.stateRoot} mono />
                <Field label={t('overview.rpcStatus')} value={t('overview.rpcOnline')} />
              </dl>
            )}
          </Show>
        </Show>
      </Section>

      <Section title={t('overview.latestBlocks')}>
        <Show keyed when={blocks.error}>
          {(error) => <ErrorBox message={(error as Error).message} />}
        </Show>
        <Show keyed when={blocks.loading} fallback={
          <Show keyed when={blocks()?.items.length} fallback={<Empty text={t('overview.noBlocks')} />}>
            {(count) => <Show keyed when={count > 0} fallback={<Empty text={t('overview.noBlocks')} />}>
              <BlockTable items={blocks()?.items ?? []} />
            </Show>}
          </Show>
        }>
          <Skeleton rows={5} />
        </Show>
      </Section>
    </div>
  );
}
