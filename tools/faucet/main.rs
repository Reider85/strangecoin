#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = strangecoin::faucet::run(&args).await {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
