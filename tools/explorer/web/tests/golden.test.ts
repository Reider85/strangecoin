import { describe, expect, it } from 'vitest';
import { ALICE, address, block, contract, detail, fixtureApi, health, searchResponse, TXID, tx } from './fixtures';

describe('golden explorer responses (S4-core-P05 shapes)', () => {
  it('search finds a transaction by txid, a block by height, an address by prefix', async () => {
    const api = fixtureApi();
    expect((await api.search(TXID)).hit).toMatchObject({ kind: 'tx', url: `/tx/${TXID}`, height: 50 });
    expect((await api.search('50')).hit).toMatchObject({ kind: 'block', url: '/block/50', height: 50 });
    expect((await api.search(ALICE)).hit).toMatchObject({ kind: 'address', url: `/address/${ALICE}`, scan_truncated: true });
    expect(searchResponse('unknown').hit).toBeNull();
  });

  it('preserves backend field names and honesty markers', async () => {
    const api = fixtureApi();
    expect(await api.health()).toEqual(health);
    expect((await api.blocks(undefined, 10)).items[0]).toEqual(block);
    expect(await api.tx(TXID)).toEqual(detail);
    expect((await api.tx(TXID)).receipt_available).toBe(true);
    expect((await api.address(ALICE)).address_index_available).toBe(false);
    expect((await api.contract('sc1bob'))).toMatchObject({
      abi: null,
      abi_available: false,
      source_verified: false,
      verification_available: false,
    });
    expect((await api.blockTxs('50')).items[0]).toEqual(tx);
    expect(contract.abi_available).toBe(false);
  });
});
