//! Minimal HTTP client shared by the faucet's RPC ledger and captcha
//! verifier. BF-S4-P02 adds a pinned rustls path for direct hCaptcha/Turnstile
//! verification; the loopback path stays in-tree for the dev-mode verifier and
//! the node RPC peer. Both paths share `parse_response` and are bounded by a
//! timeout and a response-size cap.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::error::FaucetError;

pub const VERIFIER_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;

pub fn parse_loopback_http_url(url: &str) -> Result<(SocketAddr, String), FaucetError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| FaucetError::Config("only http:// loopback URLs are allowed".into()))?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let addr: SocketAddr = authority.parse().map_err(|_| {
        FaucetError::Config(format!("bad captcha verification authority: {authority}"))
    })?;
    if !addr.ip().is_loopback() {
        return Err(FaucetError::Config(
            "captcha verification endpoint must be loopback (TLS terminates at the reverse proxy)"
                .into(),
        ));
    }
    Ok((addr, path.to_string()))
}

pub async fn post_json(
    addr: SocketAddr,
    path: &str,
    body: &str,
) -> Result<(u16, String), FaucetError> {
    let raw = timeout(
        VERIFIER_TIMEOUT,
        post_json_bounded(addr, path, body, addr.to_string()),
    )
    .await
    .map_err(|_| FaucetError::Rpc(format!("captcha verifier {addr} timed out")))??;
    parse_response(&raw)
}

async fn post_json_bounded(
    addr: SocketAddr,
    path: &str,
    body: &str,
    host: String,
) -> Result<Vec<u8>, FaucetError> {
    let mut stream = TcpStream::connect(addr)
        .await
        .map_err(|err| FaucetError::Rpc(format!("connect {addr}: {err}")))?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| FaucetError::Rpc(format!("write {addr}: {err}")))?;
    let mut raw = Vec::new();
    (&mut stream)
        .take(MAX_RESPONSE_BYTES)
        .read_to_end(&mut raw)
        .await
        .map_err(|err| FaucetError::Rpc(format!("read {addr}: {err}")))?;
    Ok(raw)
}

/// BF-S4-P02: direct HTTPS `siteverify` call. Roots are the pinned Mozilla set
/// from `webpki-roots`; no OS trust store and no runtime configuration are
/// involved, so the request is a pure function of (host, path, body, roots).
pub async fn post_json_tls(
    host: &str,
    path: &str,
    body: &str,
) -> Result<(u16, String), FaucetError> {
    let raw = timeout(VERIFIER_TIMEOUT, post_tls_bounded(host, path, body))
        .await
        .map_err(|_| FaucetError::Rpc(format!("captcha verifier {host} timed out")))??;
    parse_response(&raw)
}

async fn post_tls_bounded(host: &str, path: &str, body: &str) -> Result<Vec<u8>, FaucetError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|_| FaucetError::Config(format!("invalid captcha verifier host: {host}")))?;
    let stream = TcpStream::connect((host, 443))
        .await
        .map_err(|err| FaucetError::Rpc(format!("connect {host}:443: {err}")))?;
    let mut stream = connector
        .connect(server_name, stream)
        .await
        .map_err(|err| FaucetError::Rpc(format!("tls {host}: {err}")))?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| FaucetError::Rpc(format!("write {host}: {err}")))?;
    let mut raw = Vec::new();
    (&mut stream)
        .take(MAX_RESPONSE_BYTES)
        .read_to_end(&mut raw)
        .await
        .map_err(|err| FaucetError::Rpc(format!("read {host}: {err}")))?;
    Ok(raw)
}

fn parse_response(raw: &[u8]) -> Result<(u16, String), FaucetError> {
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| FaucetError::Rpc("http response has no header terminator".into()))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| FaucetError::Rpc("http response has no status line".into()))?;
    let body = &raw[split + 4..];
    let headers: Vec<(&str, &str)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();
    let chunked = headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("transfer-encoding") && value.contains("chunked")
    });
    let bytes = if chunked {
        decode_chunked(body)?
    } else {
        body.to_vec()
    };
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, FaucetError> {
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let eol = body[offset..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| FaucetError::Rpc("chunked http response truncated".into()))?
            + offset;
        let size_text = String::from_utf8_lossy(&body[offset..eol]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| FaucetError::Rpc("bad http chunk size".into()))?;
        offset = eol + 2;
        if size == 0 {
            return Ok(out);
        }
        if offset + size > body.len() {
            return Err(FaucetError::Rpc("chunked http response truncated".into()));
        }
        out.extend_from_slice(&body[offset..offset + size]);
        offset += size + 2;
        if offset > body.len() {
            return Err(FaucetError::Rpc("chunked http response truncated".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_url_parsing_is_strict() {
        let (addr, path) = parse_loopback_http_url("http://127.0.0.1:8123/verify").unwrap();
        assert_eq!(addr.to_string(), "127.0.0.1:8123");
        assert_eq!(path, "/verify");
        assert!(parse_loopback_http_url("https://127.0.0.1:8123/verify").is_err());
        assert!(parse_loopback_http_url("http://example.com:8123/verify").is_err());
        assert!(parse_loopback_http_url("not a url").is_err());
    }

    #[test]
    fn chunked_response_decoding() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let (status, body) = parse_response(raw).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, "hello world");
    }

    #[test]
    fn content_length_response_decoding() {
        let raw = b"HTTP/1.1 503 Unavailable\r\nContent-Length: 4\r\n\r\ndown";
        let (status, body) = parse_response(raw).unwrap();
        assert_eq!(status, 503);
        assert_eq!(body, "down");
    }
}
