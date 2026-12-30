use std::path::Path;

/// Configure WebKitGTK before GTK/WebKit is initialized.
///
/// Goals: low memory/VRAM, no disk cache, GPU acceleration where it is safe.
/// - `WEBKIT_DISABLE_DMABUF_RENDERER=1`: avoids WebKitGTK's DMA-BUF renderer,
///   which blanks/flickers or leaks GPU buffers on NVIDIA (proprietary or open
///   kernel module) and some virtual GPUs. Keeps accelerated compositing via
///   shared memory. Not set on Intel/AMD where the DMA-BUF path works well.
/// - `WEBKIT_DISABLE_COMPOSITING_MODE=1`: hardware acceleration off — pure
///   software rendering, lowest GPU/VRAM use (the in-app toggle, restart needed).
/// - `WEBKIT_DISABLE_WEBGL=1`: bubu renders no WebGL; avoids GL context setup.
/// - `JSC_useJIT=0`: JavaScriptCore interpreter only; saves ~18 MiB in the
///   WebProcess and removes JIT code pages (the UI has no CPU-heavy JS).
/// - `GTK_OVERLAY_SCROLLING=0`: keep the library/settings scrollbars visible
///   and draggable instead of using auto-hiding overlay indicators.
///
/// Every variable is only set when the user has not already set it.
pub fn configure() {
    set_if_unset("GTK_OVERLAY_SCROLLING", "0");
    let settings = crate::config::load_config(&crate::config::config_path()).settings;
    let nvidia = Path::new("/proc/driver/nvidia/version").exists()
        || Path::new("/sys/module/nvidia").exists();

    if !settings.hardware_acceleration {
        set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        set_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    } else if nvidia {
        set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    set_if_unset("WEBKIT_DISABLE_WEBGL", "1");
    // The UI is tiny and doesn't need JIT-compiled JavaScript. Disabling JIT
    // saves ~18 MiB of WebProcess PSS and avoids executable JIT pages (also
    // lowers attack surface); measured on WebKitGTK 2.54.
    set_if_unset("JSC_useJIT", "0");
}

fn set_if_unset(key: &str, value: &str) {
    if std::env::var_os(key).is_none() {
        std::env::set_var(key, value);
    }
}
