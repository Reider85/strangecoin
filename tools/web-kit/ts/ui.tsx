//! Shared presentational primitives extracted from the explorer SPA
//! (ADR-0031 Amendment F). A factory takes the SPA's translator so render
//! markup stays byte-identical and no global i18n state leaks between SPAs.

import { For, Show, type JSX } from 'solid-js';

type T = (key: string, vars?: Record<string, string>) => string;

export function createUi(t: T) {
  function Section(props: { title: string; children: JSX.Element; aside?: JSX.Element }) {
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

  function Field(props: {
    label: string;
    value: string | number | JSX.Element | null | undefined;
    mono?: boolean;
  }) {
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

  function Unavailable(props: { hint?: string }) {
    return (
      <span
        class="badge badge-unavailable"
        role="status"
        data-unavailable="true"
        title={props.hint ?? t('state.unavailableHint')}
      >
        {t('state.unavailable')}
      </span>
    );
  }

  function Notice(props: { text: string; kind?: 'info' | 'warn' }) {
    return <p class={`notice notice-${props.kind ?? 'info'}`} role="note">{props.text}</p>;
  }

  function Loading() {
    return (
      <div class="loading" role="status" aria-live="polite" data-testid="loading">
        <span class="spinner" aria-hidden="true" />
        {t('state.loading')}
      </div>
    );
  }

  function Skeleton(props: { rows?: number }) {
    return (
      <div class="skeleton" aria-hidden="true" data-testid="skeleton">
        <For each={Array.from({ length: props.rows ?? 4 }, (_, index) => index)}>
          {() => <div class="skeleton-row" />}
        </For>
      </div>
    );
  }

  function Empty(props: { text?: string }) {
    return <p class="empty" role="status">{props.text ?? t('state.empty')}</p>;
  }

  function ErrorBox(props: { message: string }) {
    return <p class="error-box" role="alert" data-testid="error">{props.message}</p>;
  }

  function StatusBadge(props: { status: string }) {
    const label = () => (t(`tx.${props.status}`) === `tx.${props.status}` ? props.status : t(`tx.${props.status}`));
    return <span class={`badge badge-${props.status}`} data-status={props.status}>{label()}</span>;
  }

  interface PaginationProps {
    nextCursor: string | null;
    hasPrev: boolean;
    onPrev: () => void;
    onNext: () => void;
  }

  function Pagination(props: PaginationProps) {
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

  function Mono(props: { value: string; title?: string }) {
    return (
      <code class="mono truncate" title={props.title ?? props.value} data-testid="mono">
        {props.value}
      </code>
    );
  }

  function MaybeShow(props: { when: boolean; children: JSX.Element }) {
    return <Show when={props.when}>{props.children}</Show>;
  }

  return {
    Section,
    Field,
    Unavailable,
    Notice,
    Loading,
    Skeleton,
    Empty,
    ErrorBox,
    StatusBadge,
    Pagination,
    Mono,
    MaybeShow,
  };
}

export type UiComponents = ReturnType<typeof createUi>;
