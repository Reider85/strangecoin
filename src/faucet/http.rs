//! Minimal loopback-only HTTP client shared by the faucet's RPC ledger and
//! the captcha verifier. Kept in-tree: adding a general HTTP/TLS client would
//! change the workspace dependency graph without a SCIP (Stage 4 pin policy).

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::error::FaucetError;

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
    let mut stream = TcpStream::connect(addr)
        .await
        .map_err(|err| FaucetError::Rpc(format!("connect {addr}: {err}")))?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| FaucetError::Rpc(format!("write {addr}: {err}")))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .await
        .map_err(|err| FaucetError::Rpc(format!("read {addr}: {err}")))?;
    parse_response(&raw)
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
