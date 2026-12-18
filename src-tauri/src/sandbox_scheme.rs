//! P42: the Python sandbox's own address (`onyx-sandbox://localhost`, or `http://onyx-sandbox.localhost` on
//! Windows and Android). The sandbox page, its worker and the bundled Python files are served here, and only
//! here may JavaScript be compiled at run time (Pyodide needs it). The app's own window keeps its strict policy:
//! no `'unsafe-eval'` there.
//!
//! The app shows this page in a hidden `<iframe sandbox="allow-scripts">` (no `allow-same-origin`), so it runs
//! with an anonymous origin: no access to the app, its storage or its commands. Its policy (sent with every
//! file, below) allows no network at all: scripts and data only from this address, workers only from `blob:`.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{Runtime, UriSchemeContext, UriSchemeResponder};

/// The scheme's name (also in the main window's `frame-src`, `tauri.conf.json`).
pub const SCHEME: &str = "onyx-sandbox";

/// Where this address may load scripts and data from: itself, in each platform's spelling.
const SELF: &str = "onyx-sandbox: http://onyx-sandbox.localhost https://onyx-sandbox.localhost";

/// The sandbox's policy. `'unsafe-eval'` and `'wasm-unsafe-eval'` are what Pyodide needs; `connect-src` only
/// reaches this address's own files (Python and its packages), so code in the sandbox has no network.
pub fn policy() -> String {
    format!(
        "default-src 'none'; script-src {SELF} 'wasm-unsafe-eval' 'unsafe-eval'; worker-src blob:; \
         connect-src {SELF}; base-uri 'none'; form-action 'none'; sandbox allow-scripts"
    )
}

/// The files this address serves: the sandbox page, its scripts (`sandbox/`, see `vite.config.ts`) and the
/// bundled Python (`pyodide/`). Anything else, or a path with `..`, `.`, `\` or an empty part, is refused.
pub fn allowed_path(uri_path: &str) -> Option<String> {
    let path = uri_path.strip_prefix('/').unwrap_or(uri_path);
    let decoded = percent_decode(path)?;
    let parts: Vec<&str> = decoded.split('/').collect();
    let clean = parts
        .iter()
        .all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', '\0', ':']));
    if !clean {
        return None;
    }
    let ok = decoded == "sandbox.html"
        || (parts.len() == 2 && parts[0] == "sandbox" && parts[1].ends_with(".js"))
        || (parts.len() == 2 && parts[0] == "pyodide");
    ok.then_some(decoded)
}

/// `%xx` decoding; `None` for anything that isn't valid UTF-8 afterwards.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The file type, by name (a `.wasm` must be `application/wasm` to be compiled while it downloads).
pub fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// The answer for `path` (already allowed) with `bytes`, or "not found".
pub fn response(path: Option<&str>, bytes: Option<Vec<u8>>) -> Response<Vec<u8>> {
    let builder = Response::builder()
        .header(header::CONTENT_SECURITY_POLICY, policy())
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        // The page has an anonymous origin, so its own files are "from elsewhere": allow it to read them.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    match (path, bytes) {
        (Some(p), Some(b)) => builder
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime_for(p))
            .body(b),
        _ => builder
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(b"Not found".to_vec()),
    }
    .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// The names of the files built into the app. Asking the app for a missing file gives its main page instead,
/// so a name is checked here first. Empty in development, where files are read from `dist/` (no stand-in).
fn embedded<R: Runtime>(app: &tauri::AppHandle<R>) -> &'static HashSet<String> {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        app.asset_resolver()
            .iter()
            .map(|(k, _)| k.trim_start_matches('/').to_string())
            .collect()
    })
}

/// Serves one request (off the main thread: the Python files are large).
pub fn handle<R: Runtime>(ctx: UriSchemeContext<'_, R>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = ctx.app_handle().clone();
    let path = allowed_path(request.uri().path());
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = path.as_deref().and_then(|p| {
            let names = embedded(&app);
            if !tauri::is_dev() && !names.contains(p) {
                return None;
            }
            app.asset_resolver().get(p.to_string()).map(|a| a.bytes)
        });
        responder.respond(response(path.as_deref(), bytes).map(Cow::<'static, [u8]>::Owned));
    });
}

/// Linux only: WebKitGTK lets a page read a custom address from another origin (the sandbox page has an
/// anonymous one, so all its own files count as "another origin") only when that address is marked as allowing
/// it. Mac, iPhone, Windows and Android allow it already. Runs on every page load; marking twice is harmless.
pub fn on_page_load<R: Runtime>(webview: &tauri::Webview<R>, _payload: &tauri::webview::PageLoadPayload<'_>) {
    #[cfg(target_os = "linux")]
    {
        let _ = webview.with_webview(|wv| {
            use webkit2gtk::{SecurityManagerExt, WebContextExt, WebViewExt};
            if let Some(manager) = wv.inner().context().and_then(|c| c.security_manager()) {
                manager.register_uri_scheme_as_cors_enabled(SCHEME);
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = webview;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sandbox_files_are_served() {
        assert_eq!(allowed_path("/sandbox.html").as_deref(), Some("sandbox.html"));
        assert_eq!(allowed_path("/sandbox/frame-abc.js").as_deref(), Some("sandbox/frame-abc.js"));
        assert_eq!(allowed_path("/pyodide/pyodide.asm.wasm").as_deref(), Some("pyodide/pyodide.asm.wasm"));
        for bad in [
            "/",
            "/index.html",
            "/assets/index-1.js",
            "/sandbox/../index.html",
            "/sandbox/%2e%2e/index.html",
            "/pyodide/..",
            "/pyodide/%2e%2e",
            "/pyodide/a/b.whl",
            "/pyodide//x",
            "/pyodide/..%5cindex.html",
            "/pyodide/%00",
            "/sandbox/frame.css",
            "/pyodide/C:x",
            "/%ff",
        ] {
            assert!(allowed_path(bad).is_none(), "{bad} must be refused");
        }
    }

    #[test]
    fn the_policy_allows_no_network_and_no_other_origin() {
        let p = policy();
        assert!(p.starts_with("default-src 'none';"));
        assert!(p.contains("sandbox allow-scripts"));
        for directive in p.split(';').map(str::trim) {
            let mut words = directive.split_whitespace();
            let name = words.next().unwrap_or("");
            for source in words {
                let ok = matches!(
                    source,
                    "'none'" | "'wasm-unsafe-eval'" | "'unsafe-eval'" | "blob:" | "onyx-sandbox:" | "allow-scripts"
                ) || source == "http://onyx-sandbox.localhost"
                    || source == "https://onyx-sandbox.localhost";
                assert!(ok, "{name} allows {source}");
                // No wildcard, no other host, no data: or the app's own address.
                assert!(!source.contains('*') && !source.contains("tauri") && !source.contains("ipc"));
            }
            if name == "worker-src" {
                assert_eq!(directive, "worker-src blob:");
            }
        }
    }

    #[test]
    fn every_answer_carries_the_policy_and_wasm_has_its_type() {
        let r = response(Some("pyodide/pyodide.asm.wasm"), Some(vec![0, 97, 115, 109]));
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "application/wasm");
        assert_eq!(r.headers()[header::CONTENT_SECURITY_POLICY], policy().as_str());
        assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        let missing = response(None, None);
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(missing.headers()[header::CONTENT_SECURITY_POLICY], policy().as_str());
        assert_eq!(mime_for("sandbox/frame-1.js"), "text/javascript; charset=utf-8");
        assert_eq!(mime_for("sandbox.html"), "text/html; charset=utf-8");
    }

    /// The app's own window must stay strict: no run-time JavaScript compiling, and the sandbox only as a frame.
    #[test]
    fn the_app_window_policy_has_no_eval_and_frames_only_the_sandbox() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = conf["app"]["security"]["csp"].as_str().unwrap();
        assert!(!csp.contains("unsafe-eval"), "{csp}");
        assert!(!csp.contains("wasm-unsafe-eval"), "{csp}");
        let frame = csp.split(';').map(str::trim).find(|d| d.starts_with("frame-src")).expect("frame-src");
        assert_eq!(frame, format!("frame-src {SELF}"));
        assert!(!csp.split(';').any(|d| d.trim().starts_with("connect-src") && d.contains(SCHEME)));
    }
}
