//! Live check of the whole install: `cargo run -p onyx-core --example full_install -- /tmp/onyx-live`
#[tokio::main]
async fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("folder"));
    let loc = onyx_core::paths::Locations {
        app: root.join("app"),
        basalt: root.join("basalt"),
        models: root.join("models"),
    };
    let progress = |p: onyx_core::Progress| {
        if p.done == 0 || p.done == p.total {
            println!("[{}] {}", p.stage, p.message)
        }
    };
    match onyx_core::runtime::install_basalt(&loc, &progress).await {
        Ok(r) => println!(
            "doctor ok={} checks={:?}",
            r.ok,
            r.checks
                .iter()
                .map(|c| format!("{}:{:?}", c.id, c.status))
                .collect::<Vec<_>>()
        ),
        Err(e) => println!("error: {e}"),
    }
}
