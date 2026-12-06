import { For, Show, type JSX } from 'solid-js';
import { t } from '../i18n';

export function Section(props: { title: string; children: JSX.Element; aside?: JSX.Element }) {
  return (
    <section class="section" aria-label={props.title}>
      <div class="section-head">
        <h2>{props.title}</h2>
        {props.aside}
      </div>
      {props.children}
    </section>
  );
}

export function Field(props: { label: string; value: string | number | JSX.Element | null | undefined; mono?: boolean }) {
  const empty = () =>
    props.value === null ||
    props.value === undefined ||
    (typeof props.value === 'string' && props.value.length === 0);

  return (
    <div class="field">
      <dt>{props.label}</dt>
      <dd class={props.mono ? 'mono' : undefined} data-testid={`field-${props.label}`}>
        <Show when={!empty()} fallback={<Unavailable />}>{props.value}</Show>
      </dd>
    </div>
  );
}

export function Unavailable(props: { hint?: string }) {
  return (
    <span class="badge badge-unavailable" role="status" data-unavailable="true" title={props.hint ?? t('state.unavailableHint')}>
      {t('state.unavailable')}
    </span>
  );
}

export function Notice(props: { text: string; kind?: 'info' | 'warn' }) {
  return <p class={`notice notice-${props.kind ?? 'info'}`} role="note">{props.text}</p>;
}

export function Loading() {
  return (
    <div class="loading" role="status" aria-live="polite" data-testid="loading">
      <span class="spinner" aria-hidden="true" />
      {t('state.loading')}
    </div>
  );
}

export function Skeleton(props: { rows?: number }) {
  return (
    <div class="skeleton" aria-hidden="true" data-testid="skeleton">
      <For each={Array.from({ length: props.rows ?? 4 }, (_, index) => index)}>
        {() => <div class="skeleton-row" />}
      </For>
    </div>
  );
}

export function Empty(props: { text?: string }) {
  return <p class="empty" role="status">{props.text ?? t('state.empty')}</p>;
}

export function ErrorBox(props: { message: string }) {
  return <p class="error-box" role="alert" data-testid="error">{props.message}</p>;
}

export function StatusBadge(props: { status: string }) {
  const label = () => t(`tx.${props.status}`) === `tx.${props.status}` ? props.status : t(`tx.${props.status}`);
  return <span class={`badge badge-${props.status}`} data-status={props.status}>{label()}</span>;
}

export interface PaginationProps {
  nextCursor: string | null;
  hasPrev: boolean;
  onPrev: () => void;
  onNext: () => void;
}

export function Pagination(props: PaginationProps) {
  return (
    <nav class="pagination" aria-label={t('a11y.paginationLabel')}>
      <button type="button" onClick={props.onPrev} disabled={!props.hasPrev} aria-label={t('action.previous')}>
        {t('action.previous')}
      </button>
      <button type="button" onClick={props.onNext} disabled={props.nextCursor === null} aria-label={t('action.next')}>
        {t('action.next')}
      </button>
    </nav>
  );
}

export function Mono(props: { value: string; title?: string }) {
  return (
    <code class="mono truncate" title={props.title ?? props.value} data-testid="mono">
      {props.value}
    </code>
  );
}

export function MaybeShow(props: { when: boolean; children: JSX.Element }) {
  return <Show when={props.when}>{props.children}</Show>;
}
