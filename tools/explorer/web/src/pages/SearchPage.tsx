import { A, useSearchParams } from '@solidjs/router';
import { createResource, createSignal, Show } from 'solid-js';
import { useApi } from '../api/context';
import { ErrorBox, Loading, Mono, Section, Unavailable } from '../components/ui';
import { t } from '../i18n';

export function SearchPage() {
  const api = useApi();
  const [params, setParams] = useSearchParams<{ q?: string }>();
  const [draft, setDraft] = createSignal(params.q ?? '');
  const [result] = createResource(
    () => params.q ?? '',
    (query) => (query.length > 0 && query.length <= 256 ? api.search(query) : null),
  );

  function submit(event: Event) {
    event.preventDefault();
    const value = draft().trim();
    if (value.length > 0 && value.length <= 256) setParams({ q: value });
  }

  return (
    <div class="page">
      <h1>{t('search.title')}</h1>

      <form class="search-bar search-bar-page" role="search" aria-label={t('a11y.searchLabel')} onSubmit={submit}>
        <label class="sr-only" for="page-search">{t('a11y.searchLabel')}</label>
        <input
          id="page-search"
          type="search"
          value={draft()}
          maxlength={256}
          placeholder={t('search.placeholder')}
          onInput={(event) => setDraft(event.currentTarget.value)}
        />
        <button type="submit">{t('action.search')}</button>
      </form>

      <Show keyed when={!params.q} fallback={
        <Show keyed when={result.error}>
          {(error) => <ErrorBox message={`${t('search.error')}: ${(error as Error).message}`} />}
        </Show>
      }>
        <p class="empty">{t('search.empty')}</p>
      </Show>

      <Show keyed when={result.loading} fallback={
        <Show keyed when={result()}>
          {(response) => (
            <Section title={`${t('search.title')}: ${response.query}`}>
              <Show keyed when={response.hit} fallback={<p class="empty">{t('search.noResults')}</p>}>
                {(hit) => (
                  <div class="search-hit">
                    <span class="badge badge-hit">{t(`search.result${hit.kind.charAt(0).toUpperCase()}${hit.kind.slice(1)}`)}</span>
                    <A href={hit.url}>
                      <Mono value={hit.id} />
                    </A>
                    <Show keyed when={hit.height !== null}>
                      <span class="muted">{hit.height}</span>
                    </Show>
                    <Show keyed when={hit.scan_truncated}>
                      <Unavailable hint={t('search.scanTruncated')} />
                    </Show>
                  </div>
                )}
              </Show>
            </Section>
          )}
        </Show>
      }>
        <Loading />
      </Show>
    </div>
  );
}
