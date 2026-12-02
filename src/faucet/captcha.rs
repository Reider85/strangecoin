//! S4-core-P06: server-side captcha verification. `Disabled` is an honest dev
//! mode (only compiled/used with `captcha_required=false` and a startup
//! warning); `Remote` verifies through a loopback endpoint behind the
//! operator's TLS-terminating reverse proxy. No success is ever fabricated.

use std::net::SocketAddr;

use serde_json::{json, Value};
use tracing::warn;

use super::config::FaucetConfig;
use super::error::FaucetError;
use super::http::{parse_loopback_http_url, post_json};

pub enum Captcha {
    Disabled,
    Remote {
        addr: SocketAddr,
        path: String,
        secret: String,
    },
}

impl Captcha {
    pub fn from_config(config: &FaucetConfig) -> Result<Self, FaucetError> {
        if !config.captcha_required {
            warn!("faucet captcha is DISABLED (dev/test only; captcha_required=false)");
            return Ok(Self::Disabled);
        }
        let secret = std::env::var(&config.captcha_secret_env).map_err(|_| {
            FaucetError::Config(format!(
                "captcha secret env var {} is not set",
                config.captcha_secret_env
            ))
        })?;
        let (addr, path) = parse_loopback_http_url(&config.captcha_verification_url)?;
        Ok(Self::Remote { addr, path, secret })
    }

    pub fn required(&self) -> bool {
        matches!(self, Self::Remote { .. })
    }

    pub async fn verify(&self, token: &str) -> Result<(), FaucetError> {
        match self {
            Self::Disabled => Ok(()),
            Self::Remote { addr, path, secret } => {
                if token.is_empty() {
                    return Err(FaucetError::CaptchaFailed("empty captcha token".into()));
                }
                let body = json!({ "secret": secret, "response": token }).to_string();
                let (status, response) = post_json(*addr, path, &body).await?;
                if status != 200 {
                    return Err(FaucetError::CaptchaFailed(format!(
                        "verifier http status {status}"
                    )));
                }
                let parsed: Value = serde_json::from_str(&response)?;
                match parsed.get("success").and_then(Value::as_bool) {
                    Some(true) => Ok(()),
                    _ => Err(FaucetError::CaptchaFailed(
                        "verifier did not return success=true".into(),
                    )),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn verifier_response(reply: &'static str) -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 4096];
            let _ = stream.read(&mut buffer).await.unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        (addr, task)
    }

    #[tokio::test]
    async fn disabled_captcha_is_explicit_and_accepts() {
        let captcha = Captcha::Disabled;
        assert!(!captcha.required());
        assert!(captcha.verify("anything").await.is_ok());
    }

    #[tokio::test]
    async fn remote_captcha_accepts_success_and_rejects_failure() {
        let (addr, task) = verifier_response(r#"{"success":true}"#).await;
        let captcha = Captcha::Remote {
            addr,
            path: "/verify".into(),
            secret: "secret".into(),
        };
        assert!(captcha.required());
        assert!(captcha.verify("token").await.is_ok());
        task.await.unwrap();

        let (addr, task) = verifier_response(r#"{"success":false}"#).await;
        let captcha = Captcha::Remote {
            addr,
            path: "/verify".into(),
            secret: "secret".into(),
        };
        assert!(matches!(
            captcha.verify("token").await,
            Err(FaucetError::CaptchaFailed(_))
        ));
        task.await.unwrap();
    }

    #[tokio::test]
    async fn empty_token_is_rejected_without_network() {
        let captcha = Captcha::Remote {
            addr: "127.0.0.1:1".parse().unwrap(),
            path: "/verify".into(),
            secret: "secret".into(),
        };
        assert!(captcha.verify("").await.is_err());
    }
}
