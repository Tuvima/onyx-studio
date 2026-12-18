//! `onyx`: manage Onyx Studio from a terminal.

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(onyx_cli::run(&args).await);
}
