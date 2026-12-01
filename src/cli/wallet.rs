//! [S4-core-P02] HD wallet CLI. Manual parsing, same style as `snapshot.rs`.
//! Offline commands never open the RocksDB chain: the mnemonic is read from
//! stdin, the keystore is plain JSON under `<data-dir>/keystore/`, and the
//! signed transaction is printed to stdout as `0x<canonical signed bytes>`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use strangecoin_core::serialize::serialize_transaction_signed;
use strangecoin_core::Transaction;
use strangecoin_wallet::{HdKeystore, Language, Mnemonic};

const DEFAULT_PATH: &str = "m/44'/1234'/0'/0/0";

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|arg| arg == name)
}

fn password() -> Result<String, String> {
    std::env::var("STRANGECOIN_WALLET_PASSWORD").map_err(|_| {
        "set STRANGECOIN_WALLET_PASSWORD (never pass secrets in argv/config.toml)".into()
    })
}

fn data_dir(args: &[String]) -> Result<PathBuf, String> {
    flag(args, "--data-dir")
        .map(PathBuf::from)
        .ok_or_else(|| "--data-dir is required for wallet commands".into())
}

fn language(args: &[String]) -> Result<Language, String> {
    match flag(args, "--language").as_deref() {
        None | Some("en") => Ok(Language::English),
        Some("ru") => Ok(Language::Russian),
        Some(other) => Err(format!("unsupported --language: {other}")),
    }
}

fn path(args: &[String]) -> Result<String, String> {
    let value = flag(args, "--path")
        .or_else(|| {
            args.iter()
                .position(|arg| arg == "derive")
                .and_then(|index| args.get(index + 1))
                .filter(|value| !value.starts_with('-'))
                .cloned()
        })
        .unwrap_or_else(|| DEFAULT_PATH.to_string());
    let parsed = strangecoin_wallet::DerivationPath::from_str(&value)
        .map_err(|e| format!("invalid --path: {e}"))?;
    Ok(parsed.to_string())
}

fn chain_id(args: &[String]) -> Result<u32, String> {
    match flag(args, "--chain-id").as_deref() {
        None => Ok(3),
        Some(value) => value
            .parse()
            .map_err(|_| format!("invalid --chain-id: {value}")),
    }
}

fn matching_keystore(
    dir: &Path,
    address: Option<&str>,
    chain_id: u32,
) -> Result<HdKeystore, String> {
    let secret = password()?;
    let candidates = HdKeystore::list(dir).map_err(|e| e.to_string())?;
    if candidates.is_empty() {
        return Err("no HD keystore found; run `wallet new` or `wallet import` first".into());
    }
    for candidate in candidates {
        let keystore = match HdKeystore::load(&secret, &candidate) {
            Ok(keystore) => keystore,
            Err(_) => continue,
        };
        match address {
            None => return Ok(keystore),
            Some(expected) => {
                if keystore.address(chain_id).map_err(|e| e.to_string())? == expected {
                    return Ok(keystore);
                }
            }
        }
    }
    Err("no HD keystore matches the requested identity/password".into())
}

fn command_new(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let words = match flag(args, "--words").as_deref() {
        None => 12,
        Some("12") => 12,
        Some("24") => 24,
        Some(other) => return Err(format!("unsupported --words: {other}")),
    };
    let mnemonic = Mnemonic::generate(language(args)?, words).map_err(|e| e.to_string())?;
    let path = path(args)?;
    let keystore =
        HdKeystore::new(&mnemonic, "", &password()?, &dir, &path).map_err(|e| e.to_string())?;
    let address = keystore
        .address(chain_id(args)?)
        .map_err(|e| e.to_string())?;
    let mut out = std::io::stdout();
    writeln!(out, "mnemonic: {}", mnemonic.phrase()).map_err(|e| e.to_string())?;
    writeln!(out, "address: {address}").map_err(|e| e.to_string())?;
    Ok(())
}

fn command_import(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let mut phrase = String::new();
    std::io::stdin()
        .read_line(&mut phrase)
        .map_err(|e| e.to_string())?;
    let mnemonic =
        Mnemonic::from_phrase(phrase.trim(), language(args)?).map_err(|e| e.to_string())?;
    let path = path(args)?;
    let keystore =
        HdKeystore::new(&mnemonic, "", &password()?, &dir, &path).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout();
    writeln!(
        out,
        "address: {}",
        keystore
            .address(chain_id(args)?)
            .map_err(|e| e.to_string())?
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        out,
        "xpub: {}",
        keystore.export_xpub().map_err(|e| e.to_string())?
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn command_export_xpub(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let keystore = matching_keystore(&dir, flag(args, "--address").as_deref(), chain_id(args)?)?;
    println!("{}", keystore.export_xpub().map_err(|e| e.to_string())?);
    Ok(())
}

fn command_derive(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let keystore = matching_keystore(&dir, flag(args, "--address").as_deref(), chain_id(args)?)?;
    let path = path(args)?;
    println!(
        "address: {}",
        keystore
            .derive_address(&path, chain_id(args)?)
            .map_err(|e| e.to_string())?
    );
    let public = keystore
        .derive_public_key(&path)
        .map_err(|e| e.to_string())?;
    println!("public_key: {}", hex::encode(public.serialize()));
    Ok(())
}

fn command_change_password(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let new = std::env::var("STRANGECOIN_WALLET_NEW_PASSWORD")
        .map_err(|_| "set STRANGECOIN_WALLET_NEW_PASSWORD".to_string())?;
    let keystore_path = HdKeystore::list(&dir)
        .map_err(|e| e.to_string())?
        .first()
        .cloned()
        .ok_or_else(|| "no HD keystore found".to_string())?;
    let mut keystore = HdKeystore::load(&password()?, &keystore_path).map_err(|e| e.to_string())?;
    keystore
        .change_password(&password()?, &new, &keystore_path)
        .map_err(|e| e.to_string())?;
    println!("password changed");
    Ok(())
}

fn command_balance(args: &[String]) -> Result<(), String> {
    let address = flag(args, "--balance").ok_or("--balance <addr> is required")?;
    let facade = crate::BlockchainFacade::open_local(&data_dir(args)?, chain_id(args)?);
    println!("{}", facade.get_balance(&address));
    Ok(())
}

fn command_mine_once(args: &[String]) -> Result<(), String> {
    let facade = crate::BlockchainFacade::open_local(&data_dir(args)?, chain_id(args)?);
    let (progress_tx, _) = std::sync::mpsc::channel();
    let shutdown = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    match facade.mine_block(progress_tx, &shutdown) {
        Some(block) => {
            println!("mined block {}", block.index);
            Ok(())
        }
        None => Err("mining did not produce a block".into()),
    }
}

fn command_send_sign(args: &[String]) -> Result<(), String> {
    let dir = data_dir(args)?;
    let chain_id = chain_id(args)?;
    let from = flag(args, "--from").ok_or("--from <addr> is required")?;
    let to = flag(args, "--to").ok_or("--to <addr> is required")?;
    let amount: u64 = flag(args, "--value")
        .ok_or("--value <u64> is required")?
        .parse()
        .map_err(|_| "invalid --value".to_string())?;
    let nonce: u64 = flag(args, "--nonce")
        .ok_or("--nonce <u64> is required")?
        .parse()
        .map_err(|_| "invalid --nonce".to_string())?;
    let keystore = matching_keystore(&dir, Some(&from), chain_id)?;
    let mut tx = Transaction::transfer(&from, &to, amount, nonce, chain_id);
    keystore
        .sign_transaction(&mut tx, &path(args)?)
        .map_err(|e| e.to_string())?;
    println!("0x{}", hex::encode(serialize_transaction_signed(&tx)));
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    if has(args, "--send") && has(args, "--sign") {
        return command_send_sign(args);
    }
    if flag(args, "--balance").is_some() {
        return command_balance(args);
    }
    if has(args, "--mine-once") {
        return command_mine_once(args);
    }
    if has(args, "--change-password") {
        return command_change_password(args);
    }
    match args
        .iter()
        .find(|arg| matches!(arg.as_str(), "new" | "import" | "export-xpub" | "derive"))
        .map(String::as_str)
    {
        Some("new") => command_new(args),
        Some("import") => command_import(args),
        Some("export-xpub") => command_export_xpub(args),
        Some("derive") => command_derive(args),
        _ => Err("unknown wallet command (expected new|import|export-xpub|derive)".into()),
    }
}
