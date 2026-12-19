use crate::abi::AbiParam;
use crate::types::{
    Account, Block, BlockHeader, CallTx, ContractAccount, CreateTx, RevealTx, SealedOpen, SealedTx,
    Transaction, TransferTx, ValidatorDepositTx,
};
use blake3;
use hex;

/// Wire format version. v7 (S1.5-FBP07, ADR-0016): the canonical header
/// encoding gains `receipts_root` (32-byte SMT commitment over the block's
/// receipts, appended after `state_root`; `HEADER_WIRE_LEN` 189 → 221).
/// v8 (S5-core-P01, ADR-0037): the header gains the `scip_signals` bitmask
/// (8 BE bytes appended after `receipts_root`; `HEADER_WIRE_LEN` 221 → 229)
/// for on-chain SCIP signaling.
/// v9 (S5-core-P03, ADR-0039, SCIP-0003): the header gains `base_fee_per_gas`
/// (8 BE bytes after `scip_signals`; `HEADER_WIRE_LEN` 229 → 237) and the
/// transaction `fee` field is replaced by `max_fee_per_gas` +
/// `max_priority_fee_per_gas` (both BE u64). The shared version byte moves with
/// every domain that embeds it (transactions, receipts, headers) — this also
/// locks the receipts-domain encoding deferred in [`serialize_receipt`]
/// (S1.5-FBP05) — so header/genesis hashes are recomputed on the bump
/// (BUG-S1-007).
/// v10 (S5-core-P04, ADR-0040, SCIP-0005): transaction tags 3 and 4 add the
/// threshold-encryption mempool carriers `Sealed` (open part + sealed AEAD
/// ciphertext) and `Reveal` (deferred opening at `H + SEALED_REVEAL_DELAY`).
/// The header layout is unchanged; the shared version byte still moves every
/// domain, so genesis hashes and golden vectors are regenerated on the bump.
/// v11 (S5-core-P07, ADR-0042, SCIP-0007): transaction tag 5 adds the gas-free
/// `ValidatorDeposit` bookkeeping variant. Same shared-version consequence:
/// all genesis hashes and golden vectors are regenerated in the same commit.
pub const FORMAT_VERSION: u8 = 11;

pub const TX_TAG_TRANSFER: u8 = 0;
pub const TX_TAG_CREATE: u8 = 1;
pub const TX_TAG_CALL: u8 = 2;
/// S5-core-P04: sealed transaction carrier (ADR-0040).
pub const TX_TAG_SEALED: u8 = 3;
/// S5-core-P04: reveal transaction opening an included carrier (ADR-0040).
pub const TX_TAG_REVEAL: u8 = 4;
/// S5-core-P07: validator deposit (ADR-0042, SCIP-0007).
pub const TX_TAG_VALIDATOR_DEPOSIT: u8 = 5;

/// Canonical value-format version for stored/snapshotted `Account` values
/// (BF-S3-P02, ADR-0024 Amendment A). Independent of [`FORMAT_VERSION`]:
/// account bytes are storage values, never a block/tx wire preimage, so a
/// bump here does not change block hashes. The first byte also acts as a
/// disambiguator against the legacy flat-JSON values (which start with `{`).
pub const ACCOUNT_FORMAT_VERSION: u8 = 2;
pub const ACCOUNT_TAG_EOA: u8 = 0;
pub const ACCOUNT_TAG_CONTRACT: u8 = 1;
pub const ACCOUNT_EOA_LEN: usize = 18;
pub const ACCOUNT_CONTRACT_LEN: usize = 82;

pub fn serialize_transaction(tx: &Transaction) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(FORMAT_VERSION);
    match tx {
        Transaction::Transfer(t) => {
            out.push(TX_TAG_TRANSFER);
            write_string(&mut out, &t.from);
            write_string(&mut out, &t.to);
            out.extend_from_slice(&t.amount.to_be_bytes());
            out.extend_from_slice(&t.max_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.max_priority_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.nonce.to_be_bytes());
            out.extend_from_slice(&t.chain_id.to_be_bytes());
            out.push(t.is_coinbase as u8);
        }
        Transaction::Create(t) => {
            out.push(TX_TAG_CREATE);
            write_string(&mut out, &t.from);
            write_bytes(&mut out, &t.init_code);
            write_bytes(&mut out, &t.init_args);
            write_string(&mut out, &encode_constructor_params(&t.constructor_params));
            out.extend_from_slice(&t.endowment.to_be_bytes());
            out.extend_from_slice(&t.gas_limit.to_be_bytes());
            out.extend_from_slice(&t.max_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.max_priority_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.nonce.to_be_bytes());
            out.extend_from_slice(&t.chain_id.to_be_bytes());
        }
        Transaction::Call(t) => {
            out.push(TX_TAG_CALL);
            write_string(&mut out, &t.from);
            write_string(&mut out, &t.to);
            write_bytes(&mut out, &t.data);
            out.extend_from_slice(&t.value.to_be_bytes());
            out.extend_from_slice(&t.gas_limit.to_be_bytes());
            out.extend_from_slice(&t.max_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.max_priority_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.nonce.to_be_bytes());
            out.extend_from_slice(&t.chain_id.to_be_bytes());
        }
        Transaction::Sealed(t) => {
            out.push(TX_TAG_SEALED);
            out.extend_from_slice(&serialize_sealed_open(&t.open));
            write_bytes(&mut out, &t.ciphertext);
        }
        Transaction::Reveal(t) => {
            out.push(TX_TAG_REVEAL);
            out.extend_from_slice(&t.chain_id.to_be_bytes());
            out.extend_from_slice(&t.sealed_txid);
            out.extend_from_slice(&t.sealed_height.to_be_bytes());
            out.extend_from_slice(&serialize_sealed_open(&t.open));
            write_bytes(&mut out, &t.ciphertext);
            out.extend_from_slice(&t.key);
            write_bytes(&mut out, &t.plaintext);
        }
        Transaction::ValidatorDeposit(t) => {
            out.push(TX_TAG_VALIDATOR_DEPOSIT);
            write_string(&mut out, &t.from);
            write_string(&mut out, &t.validator);
            out.extend_from_slice(&t.amount.to_be_bytes());
            out.extend_from_slice(&t.max_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.max_priority_fee_per_gas.to_be_bytes());
            out.extend_from_slice(&t.nonce.to_be_bytes());
            out.extend_from_slice(&t.chain_id.to_be_bytes());
        }
    }
    out
}

/// Canonical encoding of the open part of a sealed envelope (ADR-0040 §2).
/// Fixed 108 bytes: `[chain_id u32][max_fee u64][priority u64][gas_limit
/// u64][payload_size u32][nonce_commitment 32][salt 32][aead_nonce 12]`.
/// Serves as the AEAD AAD, so every open field is authenticated.
pub const SEALED_OPEN_WIRE_LEN: usize = 4 + 8 + 8 + 8 + 4 + 32 + 32 + 12;

pub fn serialize_sealed_open(open: &SealedOpen) -> Vec<u8> {
    let mut out = Vec::with_capacity(SEALED_OPEN_WIRE_LEN);
    out.extend_from_slice(&open.chain_id.to_be_bytes());
    out.extend_from_slice(&open.max_fee_per_gas.to_be_bytes());
    out.extend_from_slice(&open.max_priority_fee_per_gas.to_be_bytes());
    out.extend_from_slice(&open.gas_limit.to_be_bytes());
    out.extend_from_slice(&open.payload_size.to_be_bytes());
    out.extend_from_slice(&open.nonce_commitment);
    out.extend_from_slice(&open.salt);
    out.extend_from_slice(&open.aead_nonce);
    debug_assert_eq!(out.len(), SEALED_OPEN_WIRE_LEN);
    out
}

pub fn deserialize_sealed_open(
    bytes: &[u8],
    offset: &mut usize,
) -> Result<SealedOpen, &'static str> {
    if *offset + SEALED_OPEN_WIRE_LEN > bytes.len() {
        return Err("Buffer too short for sealed open part");
    }
    let chain_id = read_u32_be(bytes, offset)?;
    let max_fee_per_gas = read_u64_be(bytes, offset)?;
    let max_priority_fee_per_gas = read_u64_be(bytes, offset)?;
    let gas_limit = read_u64_be(bytes, offset)?;
    let payload_size = read_u32_be(bytes, offset)?;
    let mut nonce_commitment = [0u8; 32];
    nonce_commitment.copy_from_slice(&bytes[*offset..*offset + 32]);
    *offset += 32;
    let mut salt = [0u8; 32];
    salt.copy_from_slice(&bytes[*offset..*offset + 32]);
    *offset += 32;
    let mut aead_nonce = [0u8; 12];
    aead_nonce.copy_from_slice(&bytes[*offset..*offset + 12]);
    *offset += 12;
    Ok(SealedOpen {
        chain_id,
        max_fee_per_gas,
        max_priority_fee_per_gas,
        gas_limit,
        payload_size,
        nonce_commitment,
        salt,
        aead_nonce,
    })
}

pub fn serialize_transaction_signed(tx: &Transaction) -> Vec<u8> {
    let mut out = serialize_transaction(tx);
    let signature = tx.signature();
    out.extend_from_slice(&(signature.len() as u32).to_be_bytes());
    out.extend_from_slice(signature);
    out
}

pub fn txid(tx: &Transaction) -> [u8; 32] {
    // S5-core-P04 (ADR-0040, SCIP-0005): invariant #12 extends to the sealed
    // path — the identity is the ciphertext commitment `blake3(ciphertext ||
    // salt)`, not a hash over the public envelope bytes.
    if let Transaction::Sealed(sealed) = tx {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&sealed.ciphertext);
        hasher.update(&sealed.open.salt);
        return *hasher.finalize().as_bytes();
    }
    *blake3::hash(&serialize_transaction_signed(tx)).as_bytes()
}

/// Canonical receipt encoding (S1.5-P14): the leaf preimage of the receipts
/// sub-trie. Field order is fixed and lengths are explicit, so identical
/// receipts always hash to the same leaf.
///
/// S1.5-FBP05: the encoding ends with the receipt's `value_transfers`
/// (count + per-transfer from/to/amount). Receipts are derived data — never
/// persisted or transmitted, only recomputed from the chain — so the layout
/// change did not bump [`FORMAT_VERSION`] at the time; the version byte for
/// the receipts domain got locked together with the header commitment
/// (`receipts_root`, S1.5-FBP07 / FORMAT_VERSION 7).
pub fn serialize_receipt(receipt: &crate::vm::Receipt) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&receipt.txid);
    out.extend_from_slice(&receipt.block_height.to_be_bytes());
    out.extend_from_slice(&receipt.tx_index.to_be_bytes());
    out.extend_from_slice(&receipt.gas_used.to_be_bytes());
    out.push(receipt.status.canonical_byte());
    out.extend_from_slice(&(receipt.logs.len() as u32).to_be_bytes());
    for log in &receipt.logs {
        write_string(&mut out, &log.address);
        out.extend_from_slice(&(log.topics.len() as u32).to_be_bytes());
        for topic in &log.topics {
            out.extend_from_slice(topic);
        }
        write_bytes(&mut out, &log.data);
    }
    out.extend_from_slice(&(receipt.value_transfers.len() as u32).to_be_bytes());
    for transfer in &receipt.value_transfers {
        write_string(&mut out, &transfer.from);
        write_string(&mut out, &transfer.to);
        out.extend_from_slice(&transfer.amount.to_be_bytes());
    }
    out
}

/// Merkle commitment over a block's receipts (S1.5-P14): one blake3 leaf per
/// receipt, sorted for an order-independent set commitment, folded with the
/// same odd-node duplication rule as [`merkle_root`]. An empty receipt list
/// commits to `[0u8; 32]`.
pub fn compute_receipts_root(receipts: &[crate::vm::Receipt]) -> [u8; 32] {
    let mut leaves: Vec<[u8; 32]> = receipts
        .iter()
        .map(|r| *blake3::hash(&serialize_receipt(r)).as_bytes())
        .collect();
    leaves.sort_unstable();
    merkle_root(&leaves)
}

pub fn serialize_block_header(block: &Block) -> Vec<u8> {
    serialize_header(&block.header())
}

/// Canonical header encoding (identical to the block-header prefix of
/// [`serialize_block`]): the `hash` field is excluded because it is derived
/// from exactly these bytes.
pub fn serialize_header(header: &BlockHeader) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&header.index.to_be_bytes());
    out.extend_from_slice(&header.timestamp.to_be_bytes());
    write_bytes32(&mut out, &header.previous_hash);
    out.extend_from_slice(&header.tx_root);
    let target_bytes = hex::decode(&header.target).expect("Invalid target hex");
    assert_eq!(target_bytes.len(), 32, "Target must be 32 bytes");
    out.extend_from_slice(&target_bytes);
    out.extend_from_slice(&header.nonce.to_be_bytes());
    out.extend_from_slice(&header.consensus_version.to_be_bytes());
    out.extend_from_slice(&header.state_root);
    out.extend_from_slice(&header.receipts_root);
    out.extend_from_slice(&header.scip_signals.to_be_bytes());
    out.extend_from_slice(&header.base_fee_per_gas.to_be_bytes());
    out
}

/// Byte length of [`serialize_header`] output.
pub const HEADER_WIRE_LEN: usize = 1 + 8 + 8 + 32 + 32 + 32 + 8 + 4 + 32 + 32 + 8 + 8;

/// PoW hash of a header: `blake3(serialize_header(header))`.
pub fn header_hash(header: &BlockHeader) -> [u8; 32] {
    *blake3::hash(&serialize_header(header)).as_bytes()
}

/// Decode a canonical header. The `hash` field is recomputed from the
/// encoded bytes, never trusted from the wire.
pub fn deserialize_header(bytes: &[u8]) -> Result<BlockHeader, &'static str> {
    if bytes.len() != HEADER_WIRE_LEN {
        return Err("Header length mismatch");
    }
    let mut offset = 0usize;
    if bytes[offset] != FORMAT_VERSION {
        return Err("Unsupported format version");
    }
    offset += 1;
    let index = read_u64_be(bytes, &mut offset)?;
    let timestamp = read_u64_be(bytes, &mut offset)?;
    let mut previous_hash_bytes = [0u8; 32];
    previous_hash_bytes.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let previous_hash = hex::encode(previous_hash_bytes);
    let mut tx_root = [0u8; 32];
    tx_root.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let mut target_bytes = [0u8; 32];
    target_bytes.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let target = hex::encode(target_bytes);
    let nonce = read_u64_be(bytes, &mut offset)?;
    let consensus_version = read_u32_be(bytes, &mut offset)?;
    let mut state_root = [0u8; 32];
    state_root.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let mut receipts_root = [0u8; 32];
    receipts_root.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;
    let scip_signals = read_u64_be(bytes, &mut offset)?;
    let base_fee_per_gas = read_u64_be(bytes, &mut offset)?;
    debug_assert_eq!(offset, HEADER_WIRE_LEN);

    let mut header = BlockHeader {
        index,
        timestamp,
        previous_hash,
        hash: String::new(),
        nonce,
        target,
        consensus_version,
        state_root,
        tx_root,
        receipts_root,
        scip_signals,
        base_fee_per_gas,
    };
    header.hash = hex::encode(header_hash(&header));
    Ok(header)
}

pub fn merkle_root(txids: &[[u8; 32]]) -> [u8; 32] {
    if txids.is_empty() {
        return [0u8; 32];
    }
    if txids.len() == 1 {
        // Same odd-node duplication rule as every other level: a lone txid is
        // hashed with itself instead of being promoted as-is.
        let mut combined = Vec::with_capacity(64);
        combined.extend_from_slice(&txids[0]);
        combined.extend_from_slice(&txids[0]);
        return *blake3::hash(&combined).as_bytes();
    }
    let mut hashes: Vec<[u8; 32]> = txids.to_vec();
    while hashes.len() > 1 {
        let mut next = Vec::new();
        for chunk in hashes.chunks(2) {
            let mut combined = Vec::new();
            combined.extend_from_slice(&chunk[0]);
            if chunk.len() > 1 {
                combined.extend_from_slice(&chunk[1]);
            } else {
                combined.extend_from_slice(&chunk[0]);
            }
            next.push(*blake3::hash(&combined).as_bytes());
        }
        hashes = next;
    }
    hashes[0]
}

pub fn compute_tx_root(transactions: &[Transaction]) -> [u8; 32] {
    if transactions.is_empty() {
        return [0u8; 32];
    }
    let txids: Vec<[u8; 32]> = transactions.iter().map(txid).collect();
    merkle_root(&txids)
}

pub fn block_hash(block: &Block) -> [u8; 32] {
    *blake3::hash(&serialize_block_header(block)).as_bytes()
}

pub fn serialize_block(block: &Block) -> Vec<u8> {
    let mut out = serialize_block_header(block);
    out.extend_from_slice(&(block.transactions.len() as u32).to_be_bytes());
    for tx in &block.transactions {
        let tx_bytes = serialize_transaction_signed(tx);
        out.extend_from_slice(&(tx_bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(&tx_bytes);
    }
    out
}

/// Inverse of [`serialize_block`]: canonical header prefix + length-prefixed
/// signed transactions. Rejects trailing bytes and absurd transaction counts
/// before any allocation (invariant #7).
pub fn deserialize_block(bytes: &[u8]) -> Result<Block, &'static str> {
    if bytes.len() < HEADER_WIRE_LEN + 4 {
        return Err("Block too short");
    }
    let header = deserialize_header(&bytes[..HEADER_WIRE_LEN])?;
    let mut offset = HEADER_WIRE_LEN;
    let tx_count = read_u32_be(bytes, &mut offset)? as usize;
    // Every transaction needs at least its length prefix, so a count larger
    // than the remaining bytes can divide by 4 is garbage: bail before
    // reserving capacity for it.
    let remaining = bytes.len() - offset;
    if tx_count > remaining / 4 {
        return Err("Transaction count exceeds buffer");
    }
    let mut transactions = Vec::with_capacity(tx_count);
    for _ in 0..tx_count {
        let tx_len = read_u32_be(bytes, &mut offset)? as usize;
        if offset + tx_len > bytes.len() {
            return Err("Transaction length exceeds buffer");
        }
        let tx = deserialize_transaction_signed(&bytes[offset..offset + tx_len])?;
        offset += tx_len;
        transactions.push(tx);
    }
    if offset != bytes.len() {
        return Err("Trailing bytes after block");
    }
    Ok(Block::from_header(header, transactions))
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_be_bytes());
    out.extend_from_slice(b);
}

fn write_bytes32(out: &mut Vec<u8>, s: &str) {
    let bytes = hex::decode(s).expect("Invalid hex hash");
    assert_eq!(bytes.len(), 32, "Expected 32-byte hash");
    out.extend_from_slice(&bytes);
}

/// Canonical wire form of `CreateTx.constructor_params` (S1.5-FBP04):
/// the comma-joined canonical type names; an empty parameter list is the
/// empty string.
fn encode_constructor_params(params: &[AbiParam]) -> String {
    params
        .iter()
        .map(|p| p.param_type.canonical_name())
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_constructor_params(raw: &str) -> Result<Vec<AbiParam>, &'static str> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    raw.split(',')
        .map(|name| {
            let param_type =
                crate::abi::AbiType::parse(name).map_err(|_| "Invalid constructor_params type")?;
            Ok(AbiParam::new("", param_type))
        })
        .collect()
}

pub fn read_u32_be(bytes: &[u8], offset: &mut usize) -> Result<u32, &'static str> {
    if *offset + 4 > bytes.len() {
        return Err("Buffer too short for u32");
    }
    let val = u32::from_be_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
    ]);
    *offset += 4;
    Ok(val)
}

pub fn read_u64_be(bytes: &[u8], offset: &mut usize) -> Result<u64, &'static str> {
    if *offset + 8 > bytes.len() {
        return Err("Buffer too short for u64");
    }
    let val = u64::from_be_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
        bytes[*offset + 4],
        bytes[*offset + 5],
        bytes[*offset + 6],
        bytes[*offset + 7],
    ]);
    *offset += 8;
    Ok(val)
}

pub fn read_string(bytes: &[u8], offset: &mut usize) -> Result<String, &'static str> {
    let len = read_u32_be(bytes, offset)? as usize;
    if *offset + len > bytes.len() {
        return Err("Buffer too short for string");
    }
    let s = std::str::from_utf8(&bytes[*offset..*offset + len])
        .map_err(|_| "Invalid UTF-8 in string")?
        .to_string();
    *offset += len;
    Ok(s)
}

fn read_bytes(bytes: &[u8], offset: &mut usize) -> Result<Vec<u8>, &'static str> {
    let len = read_u32_be(bytes, offset)? as usize;
    if *offset + len > bytes.len() {
        return Err("Buffer too short for bytes");
    }
    let out = bytes[*offset..*offset + len].to_vec();
    *offset += len;
    Ok(out)
}

fn read_tx_tag(bytes: &[u8], offset: &mut usize) -> Result<u8, &'static str> {
    if *offset >= bytes.len() {
        return Err("Buffer too short for tx tag");
    }
    let tag = bytes[*offset];
    *offset += 1;
    match tag {
        TX_TAG_TRANSFER
        | TX_TAG_CREATE
        | TX_TAG_CALL
        | TX_TAG_SEALED
        | TX_TAG_REVEAL
        | TX_TAG_VALIDATOR_DEPOSIT => Ok(tag),
        _ => Err("Unknown transaction tag"),
    }
}

fn deserialize_unsigned_body(
    bytes: &[u8],
    offset: &mut usize,
) -> Result<Transaction, &'static str> {
    let tag = read_tx_tag(bytes, offset)?;
    match tag {
        TX_TAG_TRANSFER => {
            let from = read_string(bytes, offset)?;
            let to = read_string(bytes, offset)?;
            let amount = read_u64_be(bytes, offset)?;
            let max_fee_per_gas = read_u64_be(bytes, offset)?;
            let max_priority_fee_per_gas = read_u64_be(bytes, offset)?;
            let nonce = read_u64_be(bytes, offset)?;
            let chain_id = read_u32_be(bytes, offset)?;
            if *offset >= bytes.len() {
                return Err("Buffer too short for is_coinbase");
            }
            let is_coinbase = bytes[*offset] != 0;
            *offset += 1;
            Ok(Transaction::Transfer(TransferTx {
                from,
                to,
                amount,
                max_fee_per_gas,
                max_priority_fee_per_gas,
                nonce,
                chain_id,
                signature: Vec::new(),
                is_coinbase,
            }))
        }
        TX_TAG_CREATE => {
            let from = read_string(bytes, offset)?;
            let init_code = read_bytes(bytes, offset)?;
            let init_args = read_bytes(bytes, offset)?;
            let constructor_params_raw = read_string(bytes, offset)?;
            let constructor_params = decode_constructor_params(&constructor_params_raw)?;
            let endowment = read_u64_be(bytes, offset)?;
            let gas_limit = read_u64_be(bytes, offset)?;
            let max_fee_per_gas = read_u64_be(bytes, offset)?;
            let max_priority_fee_per_gas = read_u64_be(bytes, offset)?;
            let nonce = read_u64_be(bytes, offset)?;
            let chain_id = read_u32_be(bytes, offset)?;
            Ok(Transaction::Create(CreateTx {
                from,
                init_code,
                init_args,
                constructor_params,
                endowment,
                gas_limit,
                max_fee_per_gas,
                max_priority_fee_per_gas,
                nonce,
                chain_id,
                signature: Vec::new(),
            }))
        }
        TX_TAG_CALL => {
            let from = read_string(bytes, offset)?;
            let to = read_string(bytes, offset)?;
            let data = read_bytes(bytes, offset)?;
            let value = read_u64_be(bytes, offset)?;
            let gas_limit = read_u64_be(bytes, offset)?;
            let max_fee_per_gas = read_u64_be(bytes, offset)?;
            let max_priority_fee_per_gas = read_u64_be(bytes, offset)?;
            let nonce = read_u64_be(bytes, offset)?;
            let chain_id = read_u32_be(bytes, offset)?;
            Ok(Transaction::Call(CallTx {
                from,
                to,
                data,
                value,
                gas_limit,
                max_fee_per_gas,
                max_priority_fee_per_gas,
                nonce,
                chain_id,
                signature: Vec::new(),
            }))
        }
        TX_TAG_SEALED => {
            let open = deserialize_sealed_open(bytes, offset)?;
            let ciphertext = read_bytes(bytes, offset)?;
            Ok(Transaction::Sealed(SealedTx {
                open,
                ciphertext,
                signature: Vec::new(),
            }))
        }
        TX_TAG_REVEAL => {
            let chain_id = read_u32_be(bytes, offset)?;
            if *offset + 32 > bytes.len() {
                return Err("Buffer too short for sealed_txid");
            }
            let mut sealed_txid = [0u8; 32];
            sealed_txid.copy_from_slice(&bytes[*offset..*offset + 32]);
            *offset += 32;
            let sealed_height = read_u64_be(bytes, offset)?;
            let open = deserialize_sealed_open(bytes, offset)?;
            let ciphertext = read_bytes(bytes, offset)?;
            if *offset + 32 > bytes.len() {
                return Err("Buffer too short for reveal key");
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes[*offset..*offset + 32]);
            *offset += 32;
            let plaintext = read_bytes(bytes, offset)?;
            Ok(Transaction::Reveal(RevealTx {
                chain_id,
                sealed_txid,
                sealed_height,
                open,
                ciphertext,
                key,
                plaintext,
                signature: Vec::new(),
            }))
        }
        TX_TAG_VALIDATOR_DEPOSIT => {
            let from = read_string(bytes, offset)?;
            let validator = read_string(bytes, offset)?;
            let amount = read_u64_be(bytes, offset)?;
            let max_fee_per_gas = read_u64_be(bytes, offset)?;
            let max_priority_fee_per_gas = read_u64_be(bytes, offset)?;
            let nonce = read_u64_be(bytes, offset)?;
            let chain_id = read_u32_be(bytes, offset)?;
            Ok(Transaction::ValidatorDeposit(ValidatorDepositTx {
                from,
                validator,
                amount,
                max_fee_per_gas,
                max_priority_fee_per_gas,
                nonce,
                chain_id,
                signature: Vec::new(),
            }))
        }
        _ => Err("Unknown transaction tag"),
    }
}

pub fn deserialize_transaction(bytes: &[u8]) -> Result<Transaction, &'static str> {
    let mut offset = 0;

    if offset >= bytes.len() {
        return Err("Empty buffer");
    }
    let format_version = bytes[offset];
    offset += 1;
    if format_version != FORMAT_VERSION {
        return Err("Unsupported format version");
    }

    deserialize_unsigned_body(bytes, &mut offset)
}

/// Full round-trip parser for [`serialize_transaction_signed`]: all fields
/// plus the signature, rejecting truncated buffers and trailing bytes.
pub fn deserialize_transaction_signed(bytes: &[u8]) -> Result<Transaction, &'static str> {
    let mut offset = 0;

    if offset >= bytes.len() {
        return Err("Empty buffer");
    }
    let format_version = bytes[offset];
    offset += 1;
    if format_version != FORMAT_VERSION {
        return Err("Unsupported format version");
    }

    let mut tx = deserialize_unsigned_body(bytes, &mut offset)?;

    let sig_len = read_u32_be(bytes, &mut offset)? as usize;
    if offset + sig_len != bytes.len() {
        return Err("Signature length mismatch");
    }
    *tx.signature_mut() = bytes[offset..].to_vec();

    Ok(tx)
}

// ---------------------------------------------------------------- accounts

/// Canonical binary `Account` encoding (BF-S3-P02, ADR-0024 Amendment A,
/// ADR-0026 body encoding): `[version=2][tag][balance u64 BE][nonce u64 BE]`
/// plus `[code_hash 32][storage_root 32]` for contracts (18 / 82 bytes).
/// Pure function: same input → same bytes, no clock/RNG/I/O.
pub fn encode_account(account: &Account) -> Vec<u8> {
    let mut out = Vec::with_capacity(match account {
        Account::Eoa(_) => ACCOUNT_EOA_LEN,
        Account::Contract(_) => ACCOUNT_CONTRACT_LEN,
    });
    out.push(ACCOUNT_FORMAT_VERSION);
    match account {
        Account::Eoa(eoa) => {
            out.push(ACCOUNT_TAG_EOA);
            out.extend_from_slice(&eoa.balance.to_be_bytes());
            out.extend_from_slice(&eoa.nonce.to_be_bytes());
        }
        Account::Contract(contract) => {
            out.push(ACCOUNT_TAG_CONTRACT);
            out.extend_from_slice(&contract.balance.to_be_bytes());
            out.extend_from_slice(&contract.nonce.to_be_bytes());
            out.extend_from_slice(&contract.code_hash);
            out.extend_from_slice(&contract.storage_root);
        }
    }
    out
}

/// Strict inverse of [`encode_account`]: rejects any other version byte,
/// unknown tag, truncation or trailing bytes (fail-closed, no repair).
/// Legacy flat-JSON values are decoded at the monolith edge, not here.
pub fn decode_account(bytes: &[u8]) -> Result<Account, &'static str> {
    let mut offset = 0usize;
    if bytes.first() != Some(&ACCOUNT_FORMAT_VERSION) {
        return Err("account: unsupported format version");
    }
    offset += 1;
    let tag = *bytes.get(offset).ok_or("account: missing tag")?;
    offset += 1;
    let balance = read_u64_be(bytes, &mut offset)?;
    let nonce = read_u64_be(bytes, &mut offset)?;
    match tag {
        ACCOUNT_TAG_EOA => {
            if offset != bytes.len() {
                return Err("account: trailing bytes");
            }
            Ok(Account::eoa(balance, nonce))
        }
        ACCOUNT_TAG_CONTRACT => {
            let code_hash: [u8; 32] = bytes
                .get(offset..offset + 32)
                .ok_or("account: truncated code_hash")?
                .try_into()
                .map_err(|_| "account: truncated code_hash")?;
            offset += 32;
            let storage_root: [u8; 32] = bytes
                .get(offset..offset + 32)
                .ok_or("account: truncated storage_root")?
                .try_into()
                .map_err(|_| "account: truncated storage_root")?;
            offset += 32;
            if offset != bytes.len() {
                return Err("account: trailing bytes");
            }
            Ok(Account::Contract(ContractAccount {
                code_hash,
                storage_root,
                nonce,
                balance,
            }))
        }
        _ => Err("account: unknown tag"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Block, Transaction};

    fn sample_transfer(sender: &str) -> Transaction {
        let mut tx = Transaction::transfer(sender, "receiver1", 100, 1, 1);
        *tx.signature_mut() = vec![1, 2, 3, 4];
        tx
    }

    #[test]
    fn test_serialize_transaction_deterministic() {
        let tx = sample_transfer("sender1");
        let bytes1 = serialize_transaction(&tx);
        let bytes2 = serialize_transaction(&tx);
        assert_eq!(bytes1, bytes2);
    }

    #[test]
    fn test_serialize_transaction_different() {
        let tx1 = sample_transfer("sender1");
        let tx2 = sample_transfer("sender2");
        let bytes1 = serialize_transaction(&tx1);
        let bytes2 = serialize_transaction(&tx2);
        assert_ne!(bytes1, bytes2);
    }

    #[test]
    fn test_txid_deterministic() {
        let mut tx = Transaction::transfer("sender1", "receiver1", 100, 1, 1);
        *tx.signature_mut() = (1..=65).collect();
        let id1 = txid(&tx);
        let id2 = txid(&tx);
        assert_eq!(id1, id2);
    }

    #[test]
    fn test_roundtrip_all_variants() {
        let transfer = Transaction::transfer("sender1", "receiver1", 100, 1, 1);
        let create = Transaction::create("sender1", vec![1, 2, 3], vec![4, 5], 50, 1, 1);
        let call = Transaction::call("sender1", "receiver1", vec![9], 7, 100_000, 1, 1);
        for tx in [transfer, create, call] {
            let signed = serialize_transaction_signed(&tx);
            let decoded = deserialize_transaction_signed(&signed).unwrap();
            assert_eq!(decoded, tx);
            let unsigned = serialize_transaction(&tx);
            let decoded_u = deserialize_transaction(&unsigned).unwrap();
            assert_eq!(decoded_u, tx);
        }
    }

    #[test]
    fn test_reject_unknown_tag() {
        let mut bytes = serialize_transaction(&Transaction::transfer("a", "b", 1, 1, 1));
        bytes[1] = 9;
        assert!(deserialize_transaction(&bytes).is_err());
    }

    #[test]
    fn test_serialize_block_header_deterministic() {
        let block = Block {
            scip_signals: 0,
            base_fee_per_gas: 0,
            index: 1,
            timestamp: 1234567890,
            transactions: vec![],
            previous_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_string(),
            hash: "1111111111111111111111111111111111111111111111111111111111111111".to_string(),
            nonce: 42,
            target: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_string(),
            consensus_version: 1,
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        let bytes1 = serialize_block_header(&block);
        let bytes2 = serialize_block_header(&block);
        assert_eq!(bytes1, bytes2);
    }

    #[test]
    fn test_block_hash_deterministic() {
        let block = Block {
            scip_signals: 0,
            base_fee_per_gas: 0,
            index: 1,
            timestamp: 1234567890,
            transactions: vec![],
            previous_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_string(),
            hash: "1111111111111111111111111111111111111111111111111111111111111111".to_string(),
            nonce: 42,
            target: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_string(),
            consensus_version: 1,
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        let h1 = block_hash(&block);
        let h2 = block_hash(&block);
        assert_eq!(h1, h2);
    }
}
