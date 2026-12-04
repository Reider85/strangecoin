use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};

use opentelemetry::trace::TracerProvider as _;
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
                guard.push(format!("{}:{trace_id}", span.name));
                tracing::debug!(target = "otel", name = %span.name, %trace_id, "span exported");
            }
            while guard.len() > MAX_RETAINED_SPANS {
                guard.remove(0);
            }
            Ok(())
        }
    }
}

pub fn install() {
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(LocalSpanExporter::default())
        .build();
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
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("block_executor");
            let _guard = span.enter();
            tracing::info!("apply");
        });
        drop(provider);
        assert!(exporter
            .retained()
            .iter()
            .any(|entry| entry.starts_with("block_executor:")));
    }
}
