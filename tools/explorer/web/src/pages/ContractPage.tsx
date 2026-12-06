import { useParams } from '@solidjs/router';
import { createResource, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, Field, Loading, Mono, Notice, Section, Skeleton, Unavailable } from '../components/ui';
import { t } from '../i18n';

export function ContractPage() {
  const api = useApi();
  const params = useParams<{ address: string }>();
  const [data] = createResource(() => params.address, (address) => api.contract(address));

  return (
    <div class="page">
      <h1>{t('contract.title')} <Mono value={params.address} /></h1>

      <Show keyed when={data.error}>
        {(error) => <ErrorBox message={(error as Error).message} />}
      </Show>
      <Show keyed when={data.loading} fallback={
        <Show keyed when={data()}>
          {(info) => (
            <>
              <Section title={t('contract.title')}>
                <dl class="field-grid">
                  <Field label={t('contract.address')} value={<Mono value={info.address} />} mono />
                  <Field label={t('contract.codeSize')} value={info.code_size} />
                  <Field label={t('contract.codeHash')} value={info.code_hash} mono />
                  <Field label={t('contract.storageRoot')} value={info.storage_root} mono />
                  <Field label={t('contract.abi')} value={info.abi} />
                  <Field label={t('health.status')} value={info.source_verified ? t('tx.success') : t('contract.notVerified')} />
                </dl>
                <Show keyed when={!info.abi_available}><Unavailable hint={t('contract.abiUnavailable')} /></Show>
                <Show keyed when={!info.verification_available}><Unavailable hint={t('contract.verifyUnavailable')} /></Show>
                <Notice text={t('state.unavailableHint')} kind="warn" />
              </Section>
            </>
          )}
        </Show>
      }>
        <Skeleton rows={5} />
      </Show>
    </div>
  );
}
