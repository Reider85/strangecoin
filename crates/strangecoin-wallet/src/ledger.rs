use crate::derivation::DerivationPath;
use crate::error::{Result, WalletError};
use crate::signer::Signer;
use ledger_transport::{APDUCommand, APDUErrorCode};
use secp256k1::PublicKey;
use strangecoin_core::Transaction;

pub trait ApduTransport {
    fn exchange(&self, command: &APDUCommand<Vec<u8>>) -> std::result::Result<Vec<u8>, String>;
}

#[cfg(feature = "ledger")]
pub struct HidTransport(ledger_transport_hid::TransportNativeHID);

#[cfg(feature = "ledger")]
impl HidTransport {
    pub fn new(api: &ledger_transport_hid::hidapi::HidApi) -> std::result::Result<Self, String> {
        ledger_transport_hid::TransportNativeHID::new(api)
            .map(Self)
            .map_err(|e| e.to_string())
    }
}

#[cfg(feature = "ledger")]
impl ApduTransport for HidTransport {
    fn exchange(&self, command: &APDUCommand<Vec<u8>>) -> std::result::Result<Vec<u8>, String> {
        let answer = self.0.exchange(command).map_err(|e| e.to_string())?;
        if answer.retcode() != APDUErrorCode::NoError as u16 {
            return Err(format!("ledger APDU status 0x{:04x}", answer.retcode()));
        }
        Ok(answer.apdu_data().to_vec())
    }
}

pub struct LedgerSigner<T: ApduTransport> {
    transport: T,
}

impl<T: ApduTransport> LedgerSigner<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn get_public_key(&self, path: &DerivationPath) -> Result<PublicKey> {
        let data = encode_path(path);
        let response = self.exchange(0xE0, 0x02, &data)?;
        if response.len() != 65 || response[0] != 0x04 {
            return Err(WalletError::Ledger("unexpected public key response".into()));
        }
        Ok(PublicKey::from_slice(&response)?)
    }

    fn exchange(&self, cla: u8, ins: u8, data: &[u8]) -> Result<Vec<u8>> {
        self.transport
            .exchange(&APDUCommand {
                cla,
                ins,
                p1: 0,
                p2: 0,
                data: data.to_vec(),
            })
            .map_err(WalletError::Ledger)
    }

    pub fn sign_digest(&self, path: &DerivationPath, digest: &[u8; 32]) -> Result<[u8; 65]> {
        let mut data = encode_path(path);
        data.extend_from_slice(digest);
        let response = self.exchange(0xE0, 0x08, &data)?;
        if response.len() != 65 {
            return Err(WalletError::Ledger("unexpected signature length".into()));
        }
        let mut signature = [0u8; 65];
        signature[..64].copy_from_slice(&response[..64]);
        let recovery = match response[64] {
            27..=28 => response[64] - 27,
            value => value,
        };
        if recovery > 1 {
            return Err(WalletError::Ledger(format!(
                "invalid recovery id: {recovery}"
            )));
        }
        signature[64] = recovery;
        Ok(signature)
    }
}

fn encode_path(path: &DerivationPath) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + path.children().len() * 4);
    out.push(path.children().len() as u8);
    for child in path.children() {
        out.extend_from_slice(&child.0.to_be_bytes());
    }
    out
}

impl<T: ApduTransport> Signer for LedgerSigner<T> {
    fn sign_transaction(&self, tx: &mut Transaction, path: &str) -> Result<()> {
        let unsigned = strangecoin_core::serialize::serialize_transaction(tx);
        let digest = blake3::hash(&unsigned);
        let path = path.parse()?;
        *tx.signature_mut() = self.sign_digest(&path, digest.as_bytes())?.to_vec();
        Ok(())
    }
}
