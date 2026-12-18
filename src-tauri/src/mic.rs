//! P43: the microphone on Linux. WebKitGTK denies every microphone request unless the app answers it, so the
//! main window answers each permission request itself: it allows a request for the microphone alone (no camera,
//! no screen) from the app's own page, and only within a few seconds of the person pressing the microphone button
//! (the screen calls `arm_microphone` just before asking). Everything else is denied: camera, screen sharing,
//! location, notifications, a microphone request nobody pressed the button for, and any request from another page.
//! Windows and macOS ask the person through the system's own prompt, so this is Linux only.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a press of the microphone button allows one microphone request.
const ARM_FOR: Duration = Duration::from_secs(10);

static ARMED_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// The microphone button was pressed: the next microphone request in the next few seconds may be allowed.
pub fn arm() {
    *ARMED_AT.lock().unwrap() = Some(Instant::now());
}

/// Takes the press (one press allows one request). True when it was pressed recently enough.
fn take_armed(now: Instant) -> bool {
    ARMED_AT
        .lock()
        .unwrap()
        .take()
        .is_some_and(|at| now.saturating_duration_since(at) <= ARM_FOR)
}

/// True for the app's own page: the built-in one (`tauri://localhost`, `http(s)://tauri.localhost`) or, in a
/// development build only, the Vite server.
pub fn is_app_page(uri: &str) -> bool {
    let own = ["tauri://localhost/", "http://tauri.localhost/", "https://tauri.localhost/"];
    let with_slash = if uri.ends_with("localhost") { format!("{uri}/") } else { uri.to_string() };
    own.iter().any(|o| with_slash.starts_with(o))
        || (cfg!(debug_assertions) && (with_slash.starts_with("http://localhost:1420/")))
}

/// The decision for one microphone or camera request: allowed only for sound alone, from the app's own page,
/// after a press of the microphone button.
pub fn allow_user_media(page_uri: &str, audio: bool, video: bool, armed: bool) -> bool {
    audio && !video && armed && is_app_page(page_uri)
}

/// Answers the main window's permission requests as described at the top of this file.
#[cfg(target_os = "linux")]
pub fn install<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let _ = window.with_webview(|wv| {
        use webkit2gtk::glib::prelude::Cast;
        use webkit2gtk::{PermissionRequestExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};
        wv.inner().connect_permission_request(|view, request| {
            let allowed = match request.downcast_ref::<UserMediaPermissionRequest>() {
                Some(media) => {
                    let uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
                    let (audio, video) = (media.is_for_audio_device(), media.is_for_video_device());
                    // Taken only for a sound-only request, so a camera request can't use up a press.
                    audio && !video && is_app_page(&uri) && allow_user_media(&uri, audio, video, take_armed(Instant::now()))
                }
                None => false,
            };
            if allowed {
                request.allow();
            } else {
                request.deny();
            }
            true
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_from_the_app_page_after_a_press_is_allowed() {
        assert!(allow_user_media("tauri://localhost/", true, false, true));
        assert!(allow_user_media("http://tauri.localhost/index.html", true, false, true));
        assert!(allow_user_media("tauri://localhost", true, false, true));
        assert!(!allow_user_media("tauri://localhost/", true, false, false), "no press");
        assert!(!allow_user_media("tauri://localhost/", true, true, true), "camera too");
        assert!(!allow_user_media("tauri://localhost/", false, true, true), "camera only");
        for other in [
            "onyx-sandbox://localhost/sandbox.html",
            "http://onyx-sandbox.localhost/sandbox.html",
            "https://example.com/",
            "tauri://localhost.evil.com/",
            "http://tauri.localhost.evil.com/",
            "",
        ] {
            assert!(!allow_user_media(other, true, false, true), "{other}");
        }
    }

    #[test]
    fn a_press_allows_one_request_for_a_few_seconds() {
        // One test owns the shared press so tests running at once can't take it from each other.
        let now = Instant::now();
        assert!(!take_armed(now), "never pressed");
        arm();
        assert!(take_armed(Instant::now()));
        assert!(!take_armed(Instant::now()), "used up");
        arm();
        assert!(!take_armed(Instant::now() + ARM_FOR + Duration::from_secs(1)), "too late");
    }
}
