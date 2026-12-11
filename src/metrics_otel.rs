use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};

use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::trace::{SdkTracerProvider, SpanData, SpanExporter};
use tracing_opentelemetry::OpenTelemetryLayer;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{fmt, EnvFilter, Layer, Registry};

const MAX_RETAINED_SPANS: usize = 256;
static PROVIDER: OnceLock<SdkTracerProvider> = OnceLock::new();

#[derive(Debug, Clone, Default)]
pub struct LocalSpanExporter {
    spans: Arc<Mutex<Vec<String>>>,
}

impl LocalSpanExporter {
    pub fn retained(&self) -> Vec<String> {
        self.spans
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl SpanExporter for LocalSpanExporter {
    fn export(&self, batch: Vec<SpanData>) -> impl Future<Output = OTelSdkResult> + Send {
        let spans = Arc::clone(&self.spans);
        async move {
            let mut guard = spans
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for span in batch {
                let trace_id = span.span_context.trace_id();
                // BF-S4-P04: retain the explicit domain-derived correlation
                // field alongside the OTel trace id, so spans from different
                // tasks (block apply / sync / ACP) can be joined by it.
                let correlation = span
                    .attributes
                    .iter()
                    .find(|attribute| attribute.key.as_str() == "trace_id")
                    .map(|attribute| attribute.value.to_string())
                    .unwrap_or_else(|| "-".to_string());
                guard.push(format!("{}:{trace_id}:{correlation}", span.name));
                tracing::debug!(
                    target = "otel",
                    name = %span.name,
                    %trace_id,
                    correlation = %correlation,
                    "span exported"
                );
            }
            while guard.len() > MAX_RETAINED_SPANS {
                guard.remove(0);
            }
            Ok(())
        }
    }
}

/// BF-S4-P04: install the OTel subscriber. The local ring is always kept;
/// when `otlp_endpoint` is set an additional OTLP/gRPC batch exporter is
/// attached. A bad endpoint is fail-closed at startup (config validation
/// should have caught it first).
pub fn install(endpoint: Option<&str>) {
    let mut builder =
        SdkTracerProvider::builder().with_simple_exporter(LocalSpanExporter::default());
    if let Some(endpoint) = endpoint {
        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_tonic()
            .with_endpoint(endpoint)
            .build()
            .unwrap_or_else(|err| panic!("cannot build OTLP span exporter for {endpoint}: {err}"));
        builder = builder.with_batch_exporter(exporter);
        tracing::info!(target = "otel", %endpoint, "OTLP span exporter enabled");
    }
    let provider = builder.build();
    let _ = PROVIDER.set(provider.clone());
    let tracer = provider.tracer("strangecoin");
    let subscriber = Registry::default()
        .with(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_filter(EnvFilter::from_default_env()),
        )
        .with(OpenTelemetryLayer::new(tracer));
    let _ = tracing::subscriber::set_global_default(subscriber);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_exports_finished_spans_to_the_local_exporter() {
        let exporter = LocalSpanExporter::default();
        let provider = SdkTracerProvider::builder()
            .with_simple_exporter(exporter.clone())
            .build();
        let tracer = provider.tracer("strangecoin-test");
        let subscriber = tracing_subscriber::registry().with(OpenTelemetryLayer::new(tracer));
        let correlation = crate::trace_id("test", "shared-flow");
        tracing::subscriber::with_default(subscriber, || {
            let spans = [
                tracing::info_span!("block_executor.apply", trace_id = %correlation),
                tracing::info_span!("sync_engine.round", trace_id = %correlation),
                tracing::info_span!("acp::handler", trace_id = %correlation),
            ];
            for span in spans {
                let _guard = span.enter();
                tracing::info!("operation");
            }
        });
        drop(provider);
        let retained = exporter.retained();
        for name in ["block_executor.apply", "sync_engine.round", "acp::handler"] {
            assert!(
                retained.iter().any(|entry| {
                    let mut parts = entry.rsplitn(3, ':');
                    let found_correlation = parts.next();
                    let _otel_trace_id = parts.next();
                    let found_name = parts.next();
                    found_name == Some(name) && found_correlation == Some(correlation.as_str())
                }),
                "missing correlated span {name} in {retained:?}"
            );
        }
    }
}
