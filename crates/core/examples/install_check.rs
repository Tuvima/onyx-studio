//! Live check: download, verify and unpack the latest Basalt for this platform into a folder.
//! `cargo run -p onyx-core --example install_check -- /tmp/basalt-root`
use onyx_core::release;
#[tokio::main]
async fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("folder"));
    let r = release::fetch_latest_release().await.expect("release");
    let a = r
        .manifest
        .asset_for(&release::platform_key())
        .expect("asset")
        .clone();
    let archive = root.join(&a.name);
    std::fs::create_dir_all(&root).unwrap();
    let progress = |_p: onyx_core::Progress| {};
    release::download_asset(
        &r.urls[&a.name],
        &archive,
        Some(a.size),
        &a.sha256,
        &progress,
    )
    .await
    .expect("download");
    let dir = release::install_archive(&archive, &root, &r.manifest.version).expect("unpack");
    println!("installed at {}", dir.display());
}
