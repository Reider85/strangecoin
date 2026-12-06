import { A } from '@solidjs/router';
import { For, Show, type JSX } from 'solid-js';
import { t } from '../i18n';
import { Mono } from './ui';
import type { BlockSummary, TxSummary } from '../types';

export function TxTable(props: { items: TxSummary[]; showHeight?: boolean }) {
  return (
    <div class="table-wrap">
      <table aria-label={t('a11y.tableLabel')}>
        <thead>
          <tr>
            <th scope="col">{t('block.txIndex')}</th>
            <Show when={props.showHeight}><th scope="col">{t('tx.block')}</th></Show>
            <th scope="col">{t('tx.txid')}</th>
            <th scope="col">{t('tx.from')}</th>
            <th scope="col">{t('tx.to')}</th>
            <th scope="col">{t('tx.value')}</th>
            <th scope="col">{t('tx.nonce')}</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.items}>
            {(item) => (
              <tr>
                <td>{item.index ?? '—'}</td>
                <Show when={props.showHeight}><td>{item.height ?? '—'}</td></Show>
                <td><A href={`/tx/${encodeURIComponent(item.txid)}`}><Mono value={item.txid} /></A></td>
                <td><A href={`/address/${encodeURIComponent(item.from)}`}><Mono value={item.from} /></A></td>
                <td>
                  <Show when={item.to} fallback={<span class="muted">—</span>}>
                    {(to) => <A href={`/address/${encodeURIComponent(to())}`}><Mono value={to()} /></A>}
                  </Show>
                </td>
                <td class="numeric">{item.value}</td>
                <td class="numeric">{item.nonce}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}

export function BlockTable(props: { items: BlockSummary[] }): JSX.Element {
  return (
    <div class="table-wrap">
      <table aria-label={t('a11y.tableLabel')}>
        <thead>
          <tr>
            <th scope="col">{t('block.height')}</th>
            <th scope="col">{t('block.hash')}</th>
            <th scope="col">{t('block.txCount')}</th>
            <th scope="col">{t('block.timestamp')}</th>
            <th scope="col">{t('block.size')}</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.items}>
            {(item) => (
              <tr>
                <td class="numeric"><A href={`/block/${item.height}`}>{item.height}</A></td>
                <td><A href={`/block/${encodeURIComponent(item.hash)}`}><Mono value={item.hash} /></A></td>
                <td class="numeric">{item.tx_count}</td>
                <td class="numeric">{item.timestamp}</td>
                <td class="numeric">{item.size}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}
