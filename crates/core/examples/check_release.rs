//! Live check: fetch and verify the latest Basalt release.
//! `cargo run -p onyx-core --example check_release`
#[tokio::main]
async fn main() {
    match onyx_core::release::fetch_latest_release().await {
        Ok(r) => {
            println!(
                "verified {} (min driver {})",
                r.manifest.version, r.manifest.min_driver
            );
            for a in &r.manifest.assets {
                println!("  {} {} bytes -> {}", a.platform, a.size, r.urls[&a.name]);
            }
        }
        Err(e) => println!("error: {e}"),
    }
}
