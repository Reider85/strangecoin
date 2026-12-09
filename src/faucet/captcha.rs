//! S4-core-P06 + BF-S4-P02: server-side captcha verification. `Disabled` is
//! an honest dev mode (only with `captcha_required=false` and a startup
//! warning). `Remote` targets either a loopback verifier behind the
//! operator's TLS reverse proxy or a direct hCaptcha/Turnstile `siteverify`
//! endpoint. No success is ever fabricated; the transport is injectable so
//! mock 200/400 responses are testable without network access.

use std::future::Future;
use std::net::SocketAddr;

use serde_json::{json, Value};
use tracing::warn;

use super::config::{CaptchaProvider, FaucetConfig};
use super::error::FaucetError;
use super::http::{parse_loopback_http_url, post_json, post_json_tls};

pub const HCAPTCHA_HOST: &str = "hcaptcha.com";
pub const HCAPTCHA_PATH: &str = "/siteverify";
pub const TURNSTILE_HOST: &str = "challenges.cloudflare.com";
pub const TURNSTILE_PATH: &str = "/turnstile/v0/siteverify";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptchaTarget {
    Loopback { addr: SocketAddr, path: String },
    Https { host: String, path: String },
}

impl CaptchaTarget {
    fn for_provider(provider: CaptchaProvider, config: &FaucetConfig) -> Result<Self, FaucetError> {
        match provider {
            CaptchaProvider::Loopback => {
                let (addr, path) = parse_loopback_http_url(&config.captcha_verification_url)?;
                Ok(Self::Loopback { addr, path })
            }
            CaptchaProvider::Hcaptcha => Ok(Self::Https {
                host: HCAPTCHA_HOST.into(),
                path: HCAPTCHA_PATH.into(),
            }),
            CaptchaProvider::Turnstile => Ok(Self::Https {
                host: TURNSTILE_HOST.into(),
                path: TURNSTILE_PATH.into(),
            }),
        }
    }
}

pub enum Captcha {
    Disabled,
    Remote {
        target: CaptchaTarget,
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
        let target = CaptchaTarget::for_provider(config.captcha_provider, config)?;
        Ok(Self::Remote { target, secret })
    }

    pub fn required(&self) -> bool {
        matches!(self, Self::Remote { .. })
    }

    pub async fn verify(&self, token: &str) -> Result<(), FaucetError> {
        self.verify_with(token, |target, body| async move {
            match &target {
                CaptchaTarget::Loopback { addr, path } => post_json(*addr, path, &body).await,
                CaptchaTarget::Https { host, path } => post_json_tls(host, path, &body).await,
            }
        })
        .await
    }

    /// Injected transport for deterministic mock verification (200/400 cases).
    pub async fn verify_with<F, Fut>(&self, token: &str, post: F) -> Result<(), FaucetError>
    where
        F: FnOnce(CaptchaTarget, String) -> Fut,
        Fut: Future<Output = Result<(u16, String), FaucetError>>,
    {
        match self {
            Self::Disabled => Ok(()),
            Self::Remote { target, secret } => {
                if token.is_empty() {
                    return Err(FaucetError::CaptchaFailed("empty captcha token".into()));
                }
                let body = json!({ "secret": secret, "response": token }).to_string();
                let (status, response) = post(target.clone(), body).await?;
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
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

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

    fn remote(target: CaptchaTarget) -> Captcha {
        Captcha::Remote {
            target,
            secret: "secret".into(),
        }
    }

    #[test]
    fn provider_maps_to_the_canonical_endpoint() {
        let config = FaucetConfig::default();
        assert_eq!(
            CaptchaTarget::for_provider(CaptchaProvider::Hcaptcha, &config).unwrap(),
            CaptchaTarget::Https {
                host: HCAPTCHA_HOST.into(),
                path: HCAPTCHA_PATH.into(),
            }
        );
        assert_eq!(
            CaptchaTarget::for_provider(CaptchaProvider::Turnstile, &config).unwrap(),
            CaptchaTarget::Https {
                host: TURNSTILE_HOST.into(),
                path: TURNSTILE_PATH.into(),
            }
        );
        let config = FaucetConfig {
            captcha_verification_url: "http://127.0.0.1:8123/verify".into(),
            ..Default::default()
        };
        assert_eq!(
            CaptchaTarget::for_provider(CaptchaProvider::Loopback, &config).unwrap(),
            CaptchaTarget::Loopback {
                addr: "127.0.0.1:8123".parse().unwrap(),
                path: "/verify".into(),
            }
        );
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
        let captcha = remote(CaptchaTarget::Loopback {
            addr,
            path: "/verify".into(),
        });
        assert!(captcha.required());
        assert!(captcha.verify("token").await.is_ok());
        task.await.unwrap();

        let (addr, task) = verifier_response(r#"{"success":false}"#).await;
        let captcha = remote(CaptchaTarget::Loopback {
            addr,
            path: "/verify".into(),
        });
        assert!(matches!(
            captcha.verify("token").await,
            Err(FaucetError::CaptchaFailed(_))
        ));
        task.await.unwrap();
    }

    #[tokio::test]
    async fn empty_token_is_rejected_without_network() {
        let captcha = remote(CaptchaTarget::Loopback {
            addr: "127.0.0.1:1".parse().unwrap(),
            path: "/verify".into(),
        });
        assert!(captcha.verify("").await.is_err());
    }

    #[tokio::test]
    async fn direct_provider_uses_the_injected_transport_and_sends_the_secret() {
        let captcha = remote(CaptchaTarget::Https {
            host: HCAPTCHA_HOST.into(),
            path: HCAPTCHA_PATH.into(),
        });
        let seen: Arc<Mutex<Option<(CaptchaTarget, String)>>> = Arc::new(Mutex::new(None));
        let sink = seen.clone();
        captcha
            .verify_with("token", |target, body| {
                let sink = sink.clone();
                async move {
                    *sink.lock().unwrap() = Some((target, body));
                    Ok((200, r#"{"success":true}"#.into()))
                }
            })
            .await
            .unwrap();
        let (target, body) = seen.lock().unwrap().clone().unwrap();
        assert!(matches!(
            target,
            CaptchaTarget::Https { ref host, ref path }
                if host == HCAPTCHA_HOST && path == HCAPTCHA_PATH
        ));
        assert!(body.contains("secret"));
        assert!(body.contains("token"));
    }

    #[tokio::test]
    async fn direct_provider_maps_http_400_to_a_typed_failure() {
        let captcha = remote(CaptchaTarget::Https {
            host: TURNSTILE_HOST.into(),
            path: TURNSTILE_PATH.into(),
        });
        let error = captcha
            .verify_with("token", |_, _| async { Ok((400, "bad request".into())) })
            .await
            .unwrap_err();
        assert_eq!(error.code(), "captcha_failed");
        assert!(error.to_string().contains("400"));
    }
}
