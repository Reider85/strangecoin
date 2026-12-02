//! S4-core-P04: `sc` alias for the node binary (literal CLI form from the
//! Stage 4 spec: `sc devnet start`). Same dispatch, same exit semantics.

#[tokio::main]
async fn main() {
    strangecoin::run_async().await;
}
