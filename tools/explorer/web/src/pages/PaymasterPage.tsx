import { useParams } from '@solidjs/router';
import { createResource, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, Field, Loading, Notice, Section } from '../components/ui';
import { t } from '../i18n';

export function PaymasterPage() {
  const params = useParams();
  const api = useApi();
  const [data] = createResource(() => params.address, (address) => api.paymaster(address));

  return (
    <div class="page">
      <h1>{t('paymaster.title')}</h1>
      <Show keyed when={data.error}>
        {(error) => <ErrorBox message={`${t('state.error')}: ${(error as Error).message}`} />}
      </Show>
      <Show keyed when={data.loading} fallback={
        <Show keyed when={data()}>
          {(view) => (
            <Section title={t('paymaster.title')}>
              <Show when={!view.policy_available}>
                <Notice text={t('paymaster.policyUnavailable')} kind="warn" />
              </Show>
              <dl class="field-grid">
                <Field label={t('paymaster.contract')} value={view.contract} />
                <Field label={t('paymaster.floor')} value={view.policy_available ? view.deposit_floor : null} />
                <Field label={t('paymaster.quota')} value={view.policy_available ? `${view.quota_used ?? '—'} / ${view.per_agent_quota}` : null} />
                <Field
                  label={t('paymaster.deposit')}
                  value={view.deposit_available ? view.agent_deposit : t('paymaster.depositUnavailable')}
                />
              </dl>
              <p class="muted">{t(view.enabled ? 'paymaster.enabled' : 'paymaster.disabled')}</p>
            </Section>
          )}
        </Show>
      }>
        <Loading />
      </Show>
    </div>
  );
}
