# ECONOMICS.md — Strangecoin Founder Economics

**Document version:** 2.0 (English rewrite with code-verified corrections)
**Date:** 2026-12-22
**Original Russian v1.0:** [`ECONOMICS_RUS.md`](ECONOMICS_RUS.md) (2026-09-13)
**Status:** economic strategy memo, not a protocol specification, financial advice, or legal advice.

**Primary sources:** [`analytics/ARCHITECT.md`](analytics/ARCHITECT.md) (whose internal title is `ARCHITECT3.md`), [`analytics/ROADMAP.md`](analytics/ROADMAP.md) (internal title `ROADMAP2.md`), [`genesis.json`](genesis.json), [`genesis-testnet.json`](genesis-testnet.json), `crates/strangecoin-core/src/economics/{emission.rs,fee_market.rs,staking.rs}`, `crates/strangecoin-core/src/governance/scip.rs`, `src/consensus/mod.rs`, `src/blockchain/block_executor.rs`, `docs/ADR/0037..0042`, and `docs/SCIP/`.

> **How to read this document.** Version 2.0 replaces claims from the original memo that do not
> match the repository. Statements marked **“proposal”**, **“future SCIP”**, or **“Stage 7”**
> are plans, not existing protocol features. Statements marked **“code”** are verified against
> the current implementation. In particular, Strangecoin mainnet has not launched; the current
> genesis uses a burned testnet key and is gated by `SCIP-0001`.

---

## 0. What the code actually implements

| Area | Current reality | Evidence |
|---|---|---|
| Chain status | Mainnet not launched; public genesis key is a burned testnet key; mainnet freeze requires the offline-key procedure in `SCIP-0001` | `docs/SCIP/scip-0001-genesis-key-replacement.md`, `src/consensus/mod.rs:71-129` |
| Genesis allocation | `initial_amount: 1_000_000_000` is in atomic units: **10 SC** at `1 SC = 100_000_000` atomic units. It is credited to a single address derived from `initial_holder_pubkey` | `genesis.json:6-7`, `src/consensus/mod.rs:116-129`, `crates/strangecoin-core/src/economics/staking.rs:20-24` |
| Genesis strings | `initial_holder` was renamed to `initial_holder_pubkey`. `initial_amount` is atomic units; `max_supply_pre_tail`, `block_reward`, `tail_rate_num`, `tail_rate_den`, `target_block_time`, and `retarget_interval` are not consensus inputs | `src/consensus/mod.rs:8-41`, `crates/strangecoin-core/src/economics/emission.rs:1-57` |
| Native multisig / vesting | Not provided by genesis or the base account model. Genesis allocates to one secp256k1 public key / EOA address | `src/consensus/mod.rs:116-129`, `tests/genesis_key.rs:38-58` |
| Block reward | Starts at 50 SC per block; halves every 210,000 blocks; `INITIAL_REWARD >> (height / HALVING_INTERVAL)`; the coinbase may pay less than the formula but never more | `crates/strangecoin-core/src/economics/emission.rs:6-8,51-57`, `crates/strangecoin-core/src/state/inner.rs:450-480` |
| Tail emission | Implemented as a formula, but **not active by default**. Activation is gated by SCIP-4 (`consensus_version >= 3`). Before activation, only the halving schedule applies | `crates/strangecoin-core/src/economics/emission.rs:10-49`, `crates/strangecoin-core/src/state/inner.rs:450-455` |
| `max_supply_pre_tail` | Informational/genesis metadata and a test constant. It is **not** an enforced supply cap and does not trigger tail emission | `crates/strangecoin-core/src/economics/emission.rs:7`, `src/consensus/mod.rs:37`, `docs/ADR/0038-tail-emission-activation.md:48-50` |
| EIP-1559 fee market | Implemented, gated by SCIP-3 (`consensus_version >= 2`). Base fee is burned; priority fee goes to the miner. Before activation the zero-fee regime remains | `crates/strangecoin-core/src/economics/fee_market.rs:1-132`, `docs/ADR/0039-eip1559-fee-market.md` |
| Dev fund | Not implemented. There is no dev-fund address, coinbase split, treasury, or protocol allocation. `SCIP-0001` is the genesis-key proposal, not a dev-fund proposal | repository search for dev-fund code; `docs/SCIP/scip-0001-genesis-key-replacement.md` |
| Staking / PoS | Placeholder only: `ValidatorDeposit` exists, minimum 1000 SC, deposits are gas-free and recorded in `stake/<validator>` accounts. `sc_getValidatorSet` reports `pos_active: false`. No rewards, slashing, delegation, commission, lock-up, validator rotation, or on-chain withdrawal | `crates/strangecoin-core/src/economics/staking.rs`, `docs/ADR/0042-staking-infrastructure-placeholder.md`, `src/blockchain/rpc_backend.rs:365` |
| Infrastructure services | SDK, devnet, indexer, explorer, JSON-RPC, faucet, and metrics code exist, but billing, subscriptions, and SLAs are not part of the repository | repository layout; `docs/spec/` |
| Governance | On-chain SCIP signaling uses fixed 2016-block windows, a >=75% cumulative-work threshold, and a registry-derived activation height. Activations are monotone and final | `crates/strangecoin-core/src/governance/scip.rs:11-22,203-218`, `src/governance/mod.rs:11-28`, `docs/ADR/0037-scip-signaling-and-activation-registry.md` |

---

## Introduction

An ordinary network participant earns the way most participants do: they buy the token on the
secondary market and wait for appreciation, or they mine/stake at retail rates alongside
everyone else. They do not control emission, upgrade timing, infrastructure, or code quality.
Their return is a bet on other people's work.

A founder is in a different position. They stand at the emission source (the coinbase
transaction), understand the code and activation process, and can convert their own work
directly into tokens or services. This is not a trick or a hidden scheme; it is the standard
economics of protocol creation. What matters for a long-lived project is that the position is
built **openly** and does not depend on hidden promises.

The central principle remains: **a founder earns from position, not from prediction.** The most
reliable channels are structural: coinbase rewards if the founder mines, infrastructure that
customers pay for, and future protocol changes enacted through a transparent SCIP process.
Trading is the most volatile and least reliable channel and should not be the foundation of the
plan.

Because Strangecoin is designed with a tail-emission formula (0.6%/year, Monero-style) and a
multi-decade horizon, the founder's most valuable asset is **reputation**. A hidden premine or
undisclosed emission change can destroy the annuity the network could otherwise generate.
However, in the current repository the tail formula is not automatically active: it requires
SCIP-4 activation. The plan below is therefore split into what exists today and what must be
built explicitly through governance.

---

## 1. Structural logic: why a founder can earn more

### 1.1 The founder's four asymmetries

1. **Position at the emission source.** Each non-genesis block contains a coinbase transaction
   that mints the block reward (`src/blockchain/block_executor.rs:1010-1031`). Whoever mines
   early can receive tokens at the cost of electricity and labor rather than at the secondary
   market price. In the current repository this is a potential position, not a live income
   stream: mainnet is not launched and the genesis key must be replaced first.

2. **Converting labor into tokens at near-zero marginal cost.** Code, infrastructure, and
   operations can increase the value of the network while also positioning the founder to
   receive its rewards or sell related services. This is a real advantage, but it is not
   enforced by the protocol and it does not guarantee demand for the token.

3. **Knowledge and timing.** The founder knows the code, the SCIP process, and the activation
   registry. That knowledge is legitimate only when the roadmap and activations are public.
   Trading on non-public information creates regulatory and reputational risk. With the
   on-chain activation mechanism, the chain itself records the signaling windows and final
   activation heights; there is no code-level privilege for the author of a SCIP.

4. **First-mover infrastructure.** Explorer, indexer, public RPC, faucet, and SDK tooling must
   be operated by someone. The founder can be the first operator, but this is a business
   opportunity, not a protocol monopoly. The software is open source, and customers can choose
   another provider. No billing or subscription code exists in this repository.

### 1.2 How an ordinary participant earns (for contrast)

- **Passive holding:** buy and wait. Return is exit price minus entry price; it is a zero-sum
  bet against other buyers and provides no control over the network.
- **Retail mining (PoW):** reward share equals the participant's share of global hashrate. As
  the network grows, a new miner's share falls. A founder who mines from an early low-difficulty
  period can lock in tokens, but only if a live network exists and the founder actually mines.
- **Retail staking (Stage 7, not implemented):** in the current code there is no PoS, no
  validator reward, and no delegation commission. `ValidatorDeposit` is only a placeholder for
  a future design. Any description of staking income is a Stage 7 plan, not a current feature.

### 1.3 Comparison of income channels

| Channel | Ordinary participant | Founder | Current status |
|---|---|---|---|
| Emission | Buy on secondary market | Coinbase from mining | Implemented as block reward; mainnet not launched |
| Mining | Share of global hashrate | Potential early share while competition is low | Implemented in PoW code; requires live network and mining operation |
| Dev fund | No access | Potential tail-emission allocation | **Not implemented**; would need a new SCIP |
| Infrastructure | User of someone else's service | Operator of explorer/RPC/indexer | Code exists; monetization/billing is external |
| Staking (Stage 7) | Delegate, pays commission | Validator, receives commission | **Not implemented**; deposit placeholder only |
| Timing knowledge | Public roadmap | Code depth plus public roadmap | Public SCIP signaling; no hidden privilege |
| Parameter influence | Public signaling | Authoring and implementing a SCIP | SCIP authorship does not bypass activation rules |

The difference is positional, not magical. Implemented founder channels are income **before or
alongside distribution** (mining rewards, fees where applicable, services); ordinary
participants mostly earn **after distribution** (resale, future delegation). Several channels
in the original memo — dev fund, validator commission, slashing-based validator economics —
are not implemented and must not be counted as current income.

---

## 2. Founder income sources in the Strangecoin repository

### 2.1 Genesis allocation (Stage 0 / mainnet-freeze gate)

`genesis.json` contains `initial_holder_pubkey` and `initial_amount`
(`genesis.json:6-7`). The genesis transaction is a coinbase-like mint to the address derived
from that public key (`src/consensus/mod.rs:116-129`). Genesis is deterministic and pinned by
`EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH`; changing the allocation changes the
genesis hash and requires regenerating pinned hashes and golden vectors.

Important code facts:

- `initial_amount: 1_000_000_000` is in **atomic units**. With `1 SC = 100_000_000` atomic
  units (`staking.rs:20-24`, `docs/ADR/0002-tail-emission-vs-halving.md:51`), the current
  genesis allocation is **10 SC**, not 1,000,000,000 SC and not 5–10% of the 21,000,000 SC
  pre-tail reference amount.
- The current `initial_holder_pubkey` is the burned testnet key. `SCIP-0001` requires an
  offline-generated mainnet key before mainnet block 1. The prose of `SCIP-0001` calls the
  allocation “1,000,000,000 SC”; that wording conflicts with the atomic-unit code and should
  be corrected or explicitly reconciled before mainnet freeze.
- Genesis allocates to a single secp256k1 public key / EOA address. There is no native multisig
  account and no protocol-enforced vesting schedule. The `EXPECTED_GENESIS_HASH` pin makes the
  allocation publicly auditable, but it does not enforce a lock-up.
- If the founder wants a 5–10% allocation, that is a **different genesis decision**, not the
  current state. For orientation, 5–10% of 21,000,000 SC would be 1,050,000–2,100,000 SC
  (105,000,000,000,000–210,000,000,000,000 atomic units), which would require a new genesis
  hash, a new offline key procedure, and a conscious decision about supply and disclosure. It
  also must not be confused with the per-block emission schedule, which has no hard cap
  enforced by `max_supply_pre_tail`.
- Vesting and multisig can be approximated only outside the base protocol (for example,
  external custody or a deployed contract), and such arrangements carry their own trust and
  legal assumptions. They are not genesis guarantees.

Recommended practice if a larger allocation is ever chosen: publish the allocation table,
disclose the address and custody arrangement, use an offline-generated key, and document any
vesting or multisig arrangement separately. Do not describe a non-protocol arrangement as if
the consensus rules enforce it.

### 2.2 Early mining — “miner #1 position” (Stage 0–2, conditional on launch)

The PoW bootstrap phase is a roadmap scenario, not a live phase today. The code provides the
PoW schedule, difficulty retargeting, coinbase minting, and the node/mining plumbing. The
effective reward parameters are:

- initial reward: 50 SC per block;
- halving interval: 210,000 blocks (about 4 years at the 600-second target);
- 52,560 blocks per year at the 10-minute target;
- reward formula is a capped coinbase: the miner may underpay, but may not pay more than the
  allowed reward (`state/inner.rs:450-480`);
- on regtest before SCIP-4 activation the reward is zero; this is a devnet/test behavior, not
  a mainnet economic rule.

A founder who mines from the first live blocks can capture a large share of early rewards while
competition is low. That is an operational opportunity, not a guarantee:

- run 2+ full nodes, automatic restart, monitoring, and alerting;
- mine to a dedicated address, preferably with cold custody of accumulated funds;
- monitor uptime and missed blocks;
- track unit economics: electricity and hardware versus `block_reward_at_height` and the
  actual difficulty;
- do not assume “block 1” exists on mainnet until the mainnet launch gate is cleared.

The original “2+ years bootstrap” figure is a roadmap assumption, not something enforced by the
code. The actual duration depends on adoption, hashrate, difficulty, and launch timing.

### 2.3 Dev fund from tail emission (future SCIP, not implemented)

`SCIP-0001` is the genesis-key replacement proposal, not a dev fund. There is currently **no
dev fund, treasury address, or coinbase split** in the repository.

What exists is the tail-emission formula:

- after SCIP-4 activates (`consensus_version >= 3`), the block reward becomes
  `max(halving_schedule(height), tail_reward(total_supply))`;
- `tail_reward = (total_supply * 6) / (1000 * 52560)`, where `total_supply` is tracked by state;
- the current `genesis.json` has `tail_emission_activation_height: null`, `tail_rate_num: 6`,
  and `tail_rate_den: 1000`, but the code gate is the hash-committed consensus version, not
  the genesis activation-height field;
- mainnet/testnet activation allocations are TBD until the mainnet freeze; regtest/devnet may
  use the registry override or a small activation height.

At 21,000,000 SC of supply, the tail formula yields about 126,000 SC/year, or about 2.397 SC
per block. But the actual value depends on live `total_supply` (including genesis allocation
and reduced by fee burns), and tail activation is a governance decision through SCIP-4, not an
automatic consequence of reaching a cap.

A dev fund would require a new SCIP (the next free slot is 0008 at the time of writing: SCIP
0000–0007 are already present) and consensus changes such as a coinbase split or a dedicated
allocation rule. It would also need tests and a security-budget analysis. Until such a SCIP is
accepted, activated, and shipped, no founder income should be modeled from a dev fund. The
original “SCIP-001” label is obsolete; it points to the genesis-key proposal, not a dev fund.

### 2.4 Infrastructure as a service (Stage 4)

The repository contains code for the developer-facing stack: SDK/CLI, devnet, indexer,
explorer REST API, JSON-RPC, faucet, and metrics. The founder can operate these as services:

- public RPC gateway with a free tier and paid plans;
- explorer and indexer with sponsored placement or paid historical API access;
- faucet/devnet-as-a-service for contract developers.

However, **billing, subscription management, SLAs, and hosted-service operations are not in
this repository**. Revenue in this channel is an ordinary business service, mostly priced in
fiat or external contracts and therefore a potential hedge against token volatility. It is not
a protocol-level right and is not enforced by the chain. The original memo's example
(50 subscriptions × $20/month) is an illustrative business forecast, not a code-derived
number.

### 2.5 Validator and delegation commission (Stage 7, placeholder only)

The current repository contains only the staking infrastructure placeholder from
`S5-core-P07` / `SCIP-0007` / `ADR-0042`:

- `Transaction::ValidatorDeposit` is a gas-free consensus bookkeeping transaction;
- the minimum deposit is 1000 SC (`MIN_STAKE_ATOMIC = 1000 * 100_000_000`);
- the deposit moves funds to a `stake/<validator>` account inside the state-root-committed
  ledger;
- `validate_deposit_amount` checks an individual deposit against 5% of current `total_supply`,
  not against the validator's cumulative stake and not against “total stake”;
- `sc_getValidatorSet` reports real deposits with `pos_active: false`;
- withdrawals are only a pure-core function in v1; there is no on-chain withdrawal
  transaction or RPC in this stage;
- there are no rewards, slashing rules, validator rotation, delegation, commission, lock-up,
  or PoS consensus. `SlashingCondition` is an inactive type surface.

Therefore validator commission and staking income are **Stage 7 plans**, not current income.
A future Stage 7 design must also resolve the aggregate 5% cap question: checking each deposit
independently allows multiple deposits to accumulate beyond the intended per-validator limit.
The original “double signing = −100% stake” is not implemented.

### 2.6 Applications and development services (Stage 1.5+)

The WASM VM exists (`crates/strangecoin-vm-wasm` with wasmi), and Stage 4 provides SDK and
contract tooling. These create a market for:

- contract development and integration services;
- paid SDK integration and migration consulting;
- applications built on Strangecoin.

These are business opportunities based on expertise. They are not protocol income, and the
repository contains no service contracts or revenue guarantees.

### 2.7 Grants and external funding (Stage 6+)

External audits, formal verification, and grant applications are roadmap activities. No grant
funding is promised by the code or by this document. Any grant money would be ordinary
external financing; accounting and disclosure still apply.

### 2.8 What not to do (anti-sources)

| Anti-source | Why it destroys long-term income |
|---|---|
| Hidden premine without disclosure | The genesis hash is public and auditable; concealment becomes a trust failure and kills the annuity |
| Dumping the allocation on the market | Price collapse undermines every other channel; vesting exists for this reason |
| Trading on non-public SCIP information | Regulatory risk (insider trading, securities law) and reputational damage |
| Changing emission in one's favor without a SCIP | Breaks the activation invariant and can trigger a community fork |
| Pump-and-dump or fake volume | Illegal in many jurisdictions and creates irreversible reputational damage |
| Raising money on promises without a product | Regulatory and criminal risk in many jurisdictions |

Rule: **every implemented founder income channel should be visible on-chain or in public
accounts, and every future change must pass through the SCIP process.** This is not only
ethics; it is a condition for a multi-decade tail-emission network to retain credibility.

---

## 3. Pareto principle: where the 20% of effort goes

### 3.1 Applying 80/20 to founder economics

A founder has many possible actions (marketing, listings, airdrops, community management,
tokenomics polishing, trading, etc.). The Pareto heuristic is to focus on actions that are
**irreversible**, **structural**, or **annuity-like**. In the current repository, several of
the original “top five” are not yet real income channels:

- genesis allocation is irreversible once the mainnet genesis is frozen;
- early mining is an operational opportunity after launch;
- infrastructure services are available to operate now and after launch;
- dev fund and validator commission are future proposals that require SCIPs and consensus
  work.

### 3.2 Priority table (illustrative)

| # | Action | Stage | Effort | Potential contribution | Status / condition |
|---|---|---|---|---|---|
| 1 | Complete mainnet genesis and key gate (`SCIP-0001`, offline key, hash/tests) | pre-launch | days–weeks | prerequisite for any live income | **Required gate**; no live mainnet yet |
| 2 | Prepare mining operations (nodes, monitoring, cold address) | pre-launch → PoW | days setup + operations | potentially large early share | Conditional on launch; actual share depends on hashrate |
| 3 | Operate explorer/RPC/indexer/faucet services | Stage 4+ | weeks | fiat service revenue independent of token price | Code exists; billing/customers are external |
| 4 | Propose and implement a dev-fund SCIP | future Stage 5+ | weeks–months | future tail allocation | **Not implemented**; needs new SCIP + consensus code |
| 5 | Validator operations and delegation commission | Stage 7 | weeks–months | future stake + commission | **Not implemented**; placeholder deposits only |

The percentages in the original memo were illustrative, not forecasts. They should not be used
as commitments; actual outcomes depend on launch, adoption, fees, burn, and governance.

### 3.3 What is deliberately outside the 20%

- Paying for listings on minor exchanges before there is a product.
- Marketing before Stage 4 tooling and a live network exist.
- Repeated tokenomics changes outside SCIPs.
- Trading one's own token or trading on non-public information.
- Airdrops to mercenary audiences.

Selection rule: an action belongs in the plan only if it (a) creates a durable position,
(b) creates a real service or fee stream, or (c) is a required launch gate. Everything else
comes after the essential gates are complete.

---

## 4. Step-by-step plan (mapped to the actual repository)

The plan follows the roadmap principle of no calendar dates, dependency-driven steps, and a
Definition of Done for each step.

### Step 1 — Economic constitution of genesis (pre-launch)

**Actions (code-accurate):**

1. Decide the actual genesis allocation and key. In current code the relevant fields are
   `initial_holder_pubkey` and `initial_amount` (atomic units). `initial_holder` is an obsolete
   name.
2. Generate the mainnet key offline according to `SCIP-0001` and
   `examples/generate_offline_genesis_key.rs`. Put only the compressed public key into
   `genesis.json`.
3. If the allocation size is changed, recalculate `initial_amount` in atomic units, regenerate
   the genesis block, update `EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH` and all
   affected golden vectors and tests. Do not assume `block_reward`, `tail_rate_*`,
   `max_supply_pre_tail`, `target_block_time`, or `retarget_interval` in `genesis.json` control
   consensus: core uses its own constants (`emission.rs:3-8`, `consensus.rs:14-16`). Changing
   those parameters requires code and SCIP changes, not just editing JSON.
4. Decide how vesting and multisig/custody will work. The base protocol does not enforce them.
   Use external custody or an explicitly deployed contract if needed, and disclose the
   arrangement; do not present it as a genesis consensus rule.
5. Publish the genesis allocation, address, hash, and disclosure. Verify the hash with the
   repository tooling.
6. Prepare a dedicated mining address with cold custody of accumulated rewards.

**Definition of Done:**

- [ ] Mainnet key generated offline; only the public key is in `genesis.json`.
- [ ] `EXPECTED_GENESIS_HASH` and golden vectors match the committed genesis.
- [ ] Allocation units are documented as atomic units; no mismatch between prose and code.
- [ ] Disclosure of allocation/custody/vesting arrangements (if any) is public.
- [ ] If vesting/multisig is used, the external mechanism and its trust assumptions are
      documented separately from protocol guarantees.

### Step 2 — Mining position #1 (conditional on launch)

**Actions:**

1. Deploy 2+ full nodes (primary and backup), automatic restart, monitoring, and alerting.
2. Automate restart on failure, block-miss tracking, and operational runbooks.
3. Track the founder's block share and rewards from the first live block; use the coinbase
   recipient and block data, or the indexer.
4. Re-evaluate unit economics monthly as difficulty and reward change.
5. Keep accumulated coins on a cold address and never rely on the mining host as custody.

**Definition of Done:**

- [ ] Mining uptime is measured and reported.
- [ ] Backup node is tested with an actual failover.
- [ ] Block/reward share is recorded for future transparency.
- [ ] Accumulated rewards are moved to cold custody on a regular schedule.

### Step 3 — Infrastructure services (Stage 4+)

**Actions:**

1. Run public explorer, indexer, and JSON-RPC services using the repository components.
2. Add an external billing/subscription layer if offering paid plans; it is not built into the
   node.
3. Offer faucet/devnet services where appropriate; keep faucet mainnet fail-closed and
   testnet/regtest-only as designed.
4. Publish status, uptime, and support terms separately from the protocol documentation.

**Definition of Done:**

- [ ] Explorer/RPC are publicly reachable and monitored.
- [ ] Pricing/SLA terms exist outside the protocol docs if paid plans are offered.
- [ ] Status page reports uptime and incidents.
- [ ] No claim is made that the protocol enforces billing or service levels.

### Step 4 — Dev fund through a future SCIP (not implemented)

**Actions:**

1. Draft a *new* SCIP for a dev fund. Do not call it “SCIP-001”: SCIP-0001 is the genesis-key
   replacement. At the time of writing the next free SCIP number is 0008 or later.
2. Specify whether the fund is carved out of the block reward, tail emission, or fees; define
   the recipient address, custody, and reporting; and analyze the impact on miner/validator
   security budget.
3. Carry it through the actual SCIP process: fixed 2016-block signaling windows, >=75%
   cumulative work, registry activation height, and the monotone activation ordering.
4. Implement the consensus change in the pure core with tests, including invariant #6 (no
   reward above the formula) and activation gating.
5. Publish quarterly received/spent reports; preferably on-chain verifiable.

**Definition of Done:**

- [ ] A new SCIP document exists with a number not already used.
- [ ] Consensus implementation and tests exist only after the SCIP/ADR process.
- [ ] Activation occurs through the on-chain registry at a deterministic height.
- [ ] No dev-fund revenue is reported as current until activation and implementation exist.

### Step 5 — Validator and delegators (Stage 7, not implemented)

**Actions (future):**

1. Complete the Stage 7 PoS design: validator set, rewards, delegation, commission, slashing,
   lock-up/withdrawal, and rotation.
2. Fix the current placeholder gap: the 5% ceiling is checked per deposit against
   `total_supply`, not against a validator's cumulative stake.
3. Turn the `ValidatorDeposit` placeholder into an activated, audited staking system only
   through the appropriate SCIPs and tests.
4. If/when validator operations launch, use separate operational keys, a slashing runbook,
   and tested failover.

**Definition of Done:**

- [ ] PoS consensus, rewards, slashing, delegation, and on-chain withdrawal exist and are
      tested.
- [ ] The per-validator aggregate stake cap is enforced correctly.
- [ ] Activation follows a SCIP and a deterministic activation height.
- [ ] The runbook is tested on devnet; no validator revenue is claimed before activation.

### Step 6 — Ongoing fund governance, compliance, and reputation (whole horizon)

**Actions:**

1. Obtain legal advice on the token's status in the relevant jurisdictions **before** public
   listing.
2. Keep tax accounting for all channels (mining rewards, services, future commissions).
3. Publish changelog, ADRs, and fund reports; the project already uses public ADRs/SCIPs and
   deterministic evidence.
4. Never trade on non-public information, change emission outside a SCIP, or dump the
   allocation.

**Definition of Done:**

- [ ] Legal opinion obtained.
- [ ] Tax model documented for each active channel.
- [ ] Every economic protocol change goes through a SCIP.
- [ ] Public reports match on-chain and repository evidence.

---

## 5. Financial model (illustrative, with corrected code-based parameters)

**All numbers here are illustrative unless labeled “code.”** Actual parameters are fixed by
code and governance; changes require SCIPs and, where applicable, a new genesis.

### 5.1 Base parameters

| Parameter | Current code / value | Notes |
|---|---|---|
| Atomic units | `1 SC = 100_000_000` atomic units | `staking.rs:20-24`; `docs/ADR/0002...:51` |
| Current genesis allocation | `10 SC` (`1_000_000_000` atomic) | `genesis.json:7`; **not** 1B SC |
| Current genesis holder | Single pubkey; current key burned on testnet | `genesis.json:6`; `SCIP-0001` |
| `INITIAL_REWARD` | 50 SC per block | `emission.rs:8` |
| Halving interval | 210,000 blocks (~4 years at 10-minute target) | `emission.rs:6` |
| Blocks per year (constant) | 52,560 (365 × 24 × 6) | `emission.rs:5` |
| Target block time / retarget | 600 s / 2,016 blocks | `consensus.rs:14-15` |
| Tail rate | 0.6%/year (`6/1000`) when active | `emission.rs:3-4` |
| Tail activation | SCIP-4, `consensus_version >= 3`; not active by default | `emission.rs:10-49`, `src/governance/mod.rs:14` |
| `max_supply_pre_tail` | 21,000,000 SC metadata/constant | Not an enforced cap or trigger |
| EIP-1559 | Active only when `consensus_version >= 2`; base fee burned, tip to miner | `fee_market.rs`, `docs/ADR/0039...` |
| Initial base fee / floor | 1,000,000,000 atomic/gas / 1 atomic | `genesis.json:12-13`, `fee_market.rs:28-35` |
| Block gas limit / transfer gas | 1,000,000 / 21,000 | `crates/strangecoin-core/src/vm/gas.rs:9`, `fee_market.rs:25` |

### 5.2 Emission by halving epoch (code schedule)

Assuming blocks arrive at the 10-minute target and no tail activation changes the schedule:

| Halving epoch | Height range (blocks) | Base reward | Approx. years | Issuance per year | Total in epoch |
|---|---|---|---|---|---|
| 0 | 1–209,999 | 50 SC | 0–4 | 2,628,000 SC | 10,499,950 SC |
| 1 | 210,000–419,999 | 25 SC | 4–8 | 1,314,000 SC | 5,250,000 SC |
| 2 | 420,000–629,999 | 12.5 SC | 8–12 | 657,000 SC | 2,625,000 SC |
| 3 | 630,000–839,999 | 6.25 SC | 12–16 | 328,500 SC | 1,312,500 SC |
| 4 | 840,000–1,049,999 | 3.125 SC | 16–20 | 164,250 SC | 656,250 SC |
| 5 | 1,050,000+ | 1.5625 SC base; tail may dominate | 20+ | 82,125 SC base; at 21M supply tail ≈126,000 SC/year | tail formula |

These rows count reward-bearing heights; genesis height 0 is a separate allocation mint, not a
50 SC schedule reward. Per-year figures assume 52,560 blocks per year and are approximations.

Code facts that correct the original table:

- **Years 2–4 are not 1,314,000→657,000 SC/year.** The first halving occurs after 210,000
  blocks, about 4 years at the target rate. Until then, issuance stays at 50 SC/block
  (2,628,000 SC/year).
- **The cumulative halving-only issuance through epoch 4 is 20,343,700 SC** (plus the current
  10 SC genesis allocation). The asymptotic halving-only total would be about 21,000,000 SC,
  but tail activation is height-gated and can change the schedule before that total is reached.
- **Tail is not triggered by `max_supply_pre_tail`.** It requires SCIP-4 activation. At
  ~21M supply the formula gives about 126,000 SC/year (~2.397 SC/block). At the start of epoch
  5 (~20+ years), supply is about 20.34M SC and the tail floor is about 2.32 SC/block
  (~122,000 SC/year), still above the 1.5625 SC/block (82,125 SC/year) base reward, so if
  SCIP-4 has activated by then the tail floor dominates. The exact annual amount depends on
  live `total_supply` and fee burns.
- **Tail is not a fixed 126,000 SC/year forever.** It is 0.6% of current supply per 52,560
  blocks; if supply grows or shrinks (including fee burns), the reward changes.

### 5.3 Founder accumulation scenario (illustrative)

- **Current genesis allocation:** 10 SC, not 1,680,000 SC. A 5–10% genesis allocation is a
  future policy decision requiring a new genesis and mainnet key procedure.
- **Mining, first ~3 months solo:** 90 days × 144 blocks/day = 12,960 blocks; at 50 SC/block
  that is 648,000 SC (100% share). At ~95% share it is about 615,600 SC. This assumes a live
  mainnet, founder mining, and no halving during that period; it is a scenario, not a promise.
- **Tail/dev fund:** no dev-fund allocation exists. If a future SCIP allocated 15% of a
  126,000 SC/year tail emission, that would be ~18,900 SC/year, but only after the SCIP,
  consensus implementation, and activation; it must not be treated as a current annuity.
- **Infrastructure:** example 50 paying RPC subscriptions × $20/month = $1,000/month fiat
  revenue; this is an external business forecast, not code, and requires customers and a
  billing/operations layer.

Key model rule: **do not sell the accumulated position**. Convert it into long-term staking
(future Stage 7) and operational reliability. Selling the allocation produces one-time
revenue; holding it supports a multi-year annuity only if the network's economics and
governance remain credible.

### 5.4 Why this is more than an ordinary participant

An ordinary participant in the same model buys SC on the market (paying the previous holders'
premium), mines at their share of global hashrate, and — only in a future PoS phase — would
delegate and pay a commission. A founder can receive the same flows, but:

- at mining cost rather than market price;
- with a possible early monopoly phase if the founder is the first miner;
- with service revenue instead of service expense;
- with a potential dev-fund allocation **only if a future SCIP creates and activates it**.

None of these are guaranteed by code. The advantage is positional and conditional on launch,
execution, and transparent governance.

### 5.5 Fee-market effect on supply and income

When SCIP-3 is active (`consensus_version >= 2`):

- `base_fee_per_gas` is burned: the sender is debited and no account is credited, so
  `total_supply` decreases;
- the priority fee (`tip`) is credited to the miner;
- the coinbase reward cap is independent of the tip; tips are a separate credit;
- before activation, transactions do not pay fees and the zero-fee regime remains.

Therefore miner income after activation is block reward + priority tips, not the base fee.
Fee burns reduce total supply and thus slightly reduce the future tail formula's `total_supply`
input. Service providers charging off-chain fees are unaffected by this protocol rule.

---

## 6. Legal and reputational boundaries

This section is not legal advice. For a network with a tail-emission design and a multi-decade
horizon, the founder's reputation is a balance-sheet asset that supports future delegators,
users, and service customers. Violating these boundaries destroys it irreversibly.

1. **Full disclosure.** The genesis allocation, address, and any vesting/custody arrangement
   should be public from day one. The genesis is deterministic and hash-pinned; concealment is
   technically impossible to maintain and will be interpreted in the worst light.
2. **Vesting.** A 12-month cliff + 36-month linear schedule is a reasonable disclosure policy,
   but the base protocol does not enforce it. Enforce it through external custody or a
   separately audited contract, and describe it as such.
3. **Token vs. security is a jurisdictional question.** A founder allocation or dev fund can
   increase the risk of a token being classified as a security under tests such as Howey.
   Obtain legal advice before a public listing. Disclosure and decentralized governance
   (SCIPs) reduce but do not eliminate the risk.
4. **No trading on non-public information.** Draft SCIPs and pre-activation decisions can be
   material non-public information. A public roadmap is the legitimate basis for preparing
   infrastructure; non-public information is not.
5. **Taxes.** Mining and future validation income are generally income when received;
   infrastructure fees are ordinary business revenue. Keep records from the first block;
   reconstructing them later is hard.
6. **The fund is not the founder's pocket.** If a fund or foundation is used, use separate
   accounts, multisig/external custody, and public reporting. Fund development, audits, grants,
   and infrastructure; pay the founder through transparent channels (development contracts,
   future validation, services).

---

## 7. Risks and mitigations

| Risk | Likelihood / status | Mitigation |
|---|---|---|
| Reputational accusation of hidden premine | Low with disclosure | Full disclosure, verifiable genesis hash, public allocation table |
| Community fork over “unfair” allocation | Medium if allocation >10–15% | Keep allocation modest (e.g. 5–10% if chosen), use public disclosure and SCIP process |
| Regulatory classification as a security | Medium, jurisdiction-dependent | Legal advice before listing; disclosure; decentralized governance |
| Mainnet launch blocked by burned genesis key | **Current gate** | Complete `SCIP-0001` offline key replacement and regenerate hashes before launch |
| Genesis units/prose mismatch (`10 SC` vs “1B SC” wording) | **Current documentation risk** | Correct the prose and tests; document atomic units everywhere |
| No dev fund or validator commission in code | **Current reality** | Do not model them as income; implement only via future SCIPs |
| Tail emission inactive | **Current reality** | Security-budget analysis and SCIP-4 activation; do not assume automatic tail |
| Fee burns reduce supply/tail base | Code behavior after SCIP-3 | Model dynamic supply; keep separate fee/tip accounting |
| Per-validator 5% cap only checked per deposit | **Known placeholder gap** | Enforce aggregate cap in the Stage 7 staking design |
| Activation delay mismatch (2016 blocks ≈14 days vs “~3 months” comments) | **Documentation/process discrepancy** | Decide the intended delay and align docs, tests, and SCIP records |
| Mining downtime during bootstrap | Medium | 2+ nodes, auto-restart, alerts, backup power/connectivity |
| Slashing in future PoS | Low with runbook, not active yet | Separate keys, tested runbook, failover; no slashing exists today |
| Dependence of all channels on SC price | High | Fiat infrastructure services as a hedge; avoid dumping accumulated tokens |
| Founder is a single point of failure | High at start | Documentation, strangler decomposition, co-maintainers, public process |
| Reputation destroyed by one incident | Low but irreversible | Rule §2.8: every implemented channel visible on-chain/public |

---

## 8. Control metrics (monthly review)

- Share of blocks and coinbase rewards received by founder/fund addresses (from block data,
  indexer, or explorer).
- Supply and issuance metrics via `sc_getEmissionInfo`; current `total_supply`; fee burns and
  their effect on supply.
- For any future fund: balance, vesting schedule compliance, runway in months, and quarterly
  received/spent reports. Currently not applicable — no fund exists.
- Infrastructure revenue: MRR, paying customers, uptime; these are external business metrics.
- Future Stage 7 metrics: delegated stake, validator uptime, commission/epoch, slashing
  events. Currently `sc_getValidatorSet` reports `pos_active: false`.
- No metric should be hidden: anything measured is published.

---

## 9. Open questions and answers from the code

### Answered by the code

1. **Is the current genesis allocation 5–10% of supply?**
   **No.** `initial_amount` is `1_000_000_000` atomic units = 10 SC. A 5–10% allocation would
   be 1,050,000–2,100,000 SC and would require a new genesis, new hashes/vectors, a new offline
   key, and an explicit decision.
2. **Does `initial_holder` exist?**
   **No.** The field is `initial_holder_pubkey`; genesis derives a single address from that
   public key. There is no native multisig or protocol vesting.
3. **Is `max_supply_pre_tail` a hard cap, and does tail start after it?**
   **No.** It is metadata/a test constant. Tail is gated by SCIP-4 (`consensus_version >= 3`)
   and uses current `total_supply`; `tail_emission_activation_height` in the genesis file is
   not the controlling gate.
4. **Is the dev fund `SCIP-001`?**
   **No.** `SCIP-0001` is the genesis-key replacement. No dev fund exists in code. A new SCIP
   (next free number 0008 at the time of writing) is required.
5. **Do genesis fields control block reward, halving, tail, or retarget parameters?**
   **No.** Core uses hardcoded constants in `emission.rs` and `consensus.rs`. The JSON fields
   are informational metadata or validation inputs, not consensus overrides.
6. **Is EIP-1559 implemented?**
   **Yes, behind SCIP-3 gating.** When active, base fee is burned and priority fee goes to the
   miner. Before activation, no fee is charged. Transfer gas is 21,000; block gas limit is
   1,000,000.
7. **Is PoS/validator income implemented?**
   **No.** Only `ValidatorDeposit` placeholder logic exists. No rewards, slashing, delegation,
   commission, lock-up, rotation, or on-chain withdrawal; `pos_active: false`. The 5% cap is
   checked per deposit, not cumulatively.
8. **Does the genesis fund have a native 2-of-3 multisig?**
   **No.** Genesis allocates to a single secp256k1 pubkey-derived address. Separate custody or
   a deployed contract is required for multisig-like control, and it is not enforced by the
   protocol.
9. **Does the code enforce the original “2-year bootstrap” or “Stage 0–2” timeline?**
   **No.** Those are roadmap scenarios; code only enforces consensus parameters and activation
   heights.
10. **Is a 3-month activation warning enforced?**
    **Not by the current delay constant.** `DEFAULT_ACTIVATION_DELAY = 2016` blocks; at a
    10-minute target that is about 14 days. Comments/docs mentioning ~3 months should be
    aligned before mainnet.
11. **Do the original year 2–4 emission numbers match code?**
    **No.** The first halving is at 210,000 blocks (~4 years). Years 2–4 remain at 50 SC/block
    (2,628,000 SC/year barring tail activation). See the corrected table in §5.2.
12. **Is infrastructure billing implemented?**
    **No.** Explorer/RPC/indexer code exists, but billing, subscriptions, and SLAs are external
    business systems.

### Still open (policy/legal decisions)

1. **Final genesis allocation size:** current code says 10 SC; whether to change it to 5–10%
   (or other) is an open pre-mainnet decision. Any change requires a new genesis and hashes.
2. **Dev-fund rate and design:** 10% vs 15% vs 20% of what (tail, block reward, or fees), the
   recipient/custody, and the security-budget impact are open; a new SCIP is required.
3. **Vesting and custody form:** external multisig vs. deployed contract vs. other legal
   custody. The protocol enforces neither.
4. **Jurisdiction and fund/entity form:** open; resolve before public listing.
5. **Validator commission ceiling:** no delegation/commission exists yet; a future Stage 7
   SCIP could impose a ceiling if desired.
6. **Treasury/accumulation policy:** whether to stake a future fund's holdings, hold liquidity
   for grants/audits, or both is an open treasury policy. No fund exists today.
7. **Activation-delay consistency and aggregate stake cap:** align the intended mainnet
   activation delay with the code and fix the placeholder staking cap before Stage 7.

---

## Code references

- Genesis schema and loading: `src/consensus/mod.rs:8-156`, `genesis.json`, `genesis-testnet.json`
- Genesis key procedure and discrepancy note: `docs/SCIP/scip-0001-genesis-key-replacement.md`
- Emission and tail formula: `crates/strangecoin-core/src/economics/emission.rs`
- Tail activation ADR: `docs/ADR/0038-tail-emission-activation.md`
- Block reward application and coinbase cap: `crates/strangecoin-core/src/state/inner.rs:450-480`
- Fee market: `crates/strangecoin-core/src/economics/fee_market.rs`, `docs/ADR/0039-eip1559-fee-market.md`
- Staking placeholder: `crates/strangecoin-core/src/economics/staking.rs`, `docs/ADR/0042-staking-infrastructure-placeholder.md`
- SCIP signaling and registry: `crates/strangecoin-core/src/governance/scip.rs`, `src/governance/mod.rs`, `docs/ADR/0037-scip-signaling-and-activation-registry.md`
- Consensus constants: `crates/strangecoin-core/src/consensus.rs:5-16`
- RPC honesty (`pos_active: false`): `src/blockchain/rpc_backend.rs:365`
