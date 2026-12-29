# bubu

![image]([https://github.com/FreeVisionz/bubu/tree/6e02c2373fbf21dc4b1e4514191927332ac9b4e5/assets](https://github.com/FreeVisionz/bubu/blob/6e02c2373fbf21dc4b1e4514191927332ac9b4e5/assets/bubu-app-icon.svg))

Offline soundboard for Linux with a virtual microphone. Rust/Tauri 2 backend, Svelte 5 + Vite frontend, supports PipeWire and PulseAudio, runs on Wayland and X11. Source: <https://github.com/FreeVisionz/bubu>.

Play sounds into a virtual microphone so Discord, games and voice chat hear them, while you still hear them locally. Everything works without a network connection — there are no update checks, web fonts, CDNs or telemetry.

## Download

Release binaries are on the [v0.1.0 release page](https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0): `.deb` (tested on Ubuntu 24.04; Debian 13+ expected), `.rpm` (tested on Fedora 41), `.AppImage`, single-file Flatpak bundle (GNOME Platform 51 runtime) and an Arch package built with the AUR recipe. Every asset was installed/launched and tested before upload; see [docs/PACKAGING.md](docs/PACKAGING.md#verified-builds-v010).

## Features

- **Virtual microphone** — creates `bubu Virtual Sink`, `bubu Virtual Microphone` and a microphone loopback so your real voice + soundboard audio are mixed into the mic apps select. Toggle *Microphone in virtual mic* to pass your voice through or send only sounds.
- **Two backends, auto-detected**
  - **PipeWire** (native `pipewire` crate): creates a null sink + virtual source, owns its own links, opens two 48 kHz f32 streams (virtual mic + local monitor), and enumerates/routes apps from the PipeWire registry.
  - **PulseAudio** (`pactl` + `libpulse-simple`): loads `module-null-sink`, `module-remap-source` and `module-loopback`, moves sink-inputs/source-outputs, and unloads its modules on exit (also on SIGTERM/SIGINT). Stale `bubu` modules from a crash are cleaned on next start (only exact bubu module types/names are touched). Inside the Flatpak sandbox this is the only backend: `Auto` selects it over the sandboxed PulseAudio socket (which PipeWire desktops provide via pipewire-pulse), and the native PipeWire option is hidden because Flatpak only offers an unscoped whole-graph PipeWire socket permission.
  - Selectable from a styled dropdown in Settings; changing the preference prompts **Restart bubu?** (Later keeps the choice with a clickable pending-restart note; Restart now reloads the app through Tauri's clean restart path, so PulseAudio modules/PipeWire nodes shut down and the new backend starts). Outside Flatpak, Auto prefers PipeWire and falls back to PulseAudio.
- **Audio engine** — Symphonia decodes `mp3`, `wav`, `aiff`, `caf`, `flac`, `ogg`/`vorbis`, `opus` (pure-Rust `symphonia-opus`), `mka`/`mkv`, `m4a`/`aac`, `alac` and `webm`, resampling incrementally to 48 kHz stereo f32. Clips up to **10 minutes** are accepted. Short clips (≤30 s) decode once into a bounded **32 MiB LRU PCM cache** and preload for instant hotkeys. Longer clips are **stream-validated at import and stream-decoded during playback** through a 2-second ring buffer (~768 KiB per voice, decoded on a worker thread) instead of allocating their full PCM: at most four streaming voices overlap, active in-memory voice PCM is capped at **64 MiB**, and finished/stopped streams cancel their decoder thread promptly. A stalled target (broken output stream) stops holding back the ring after 500 ms and resyncs if it recovers. Mid-stream decode errors and early EOF more than 1 s short of the expected duration (truncated/changed file) stop the now-playing marker and raise a UI notice. Durations are persisted/probed from headers (headerless files are stream-measured once). PipeWire streams render exactly the server's requested frames per graph cycle (256-frame latency hint) and pause after ~1 s of silence. PulseAudio players write 256-frame blocks with a 20 ms target buffer and park on a condvar when idle instead of mixing silence. The now-playing tracker emits Tauri events from its own thread so hotkey dispatch never waits on the UI.
- **Sound library** — icon buttons in the toolbar add files/folders, clear the library, refresh, switch grid/list and stop all sounds; native file/folder dialogs are used (never Dolphin/`xdg-open`). Folder import recurses up to depth 8, stops at 1000 directories / 500 audio files (directory stacks are capped during traversal), skips hidden entries and symlinks. Imports reject files over 1 GiB, reserve destinations with `create_new`/`O_NOFOLLOW` (no overwrite or symlink following), and clean up partial files on failure. Files are copied to `~/.local/share/bubu/library`; duplicates get a `-2` suffix and display names are disambiguated. **REFRESH** rescans, re-probes durations and clears cached PCM so externally replaced files play their new content; **CLEAR** requires confirmation. Library mutations are serialised; scans ignore symlinks/non-regular files; deletes only touch direct regular children and commit metadata only after the file removal succeeds; the library directory itself must be a real directory.
- **Global hotkeys** — bind any single physical key to a sound or to *STOP ALL*. On both Wayland and X11 bubu reads `/dev/input/event*` read-only via evdev, never grabbing devices, so typing and games are unaffected. Hardened: read-only `O_RDONLY | O_CLOEXEC | O_NONBLOCK` opens (no write access, no `EVIOCGRAB`), `poll(2)` instead of busy-waiting, keyboard-capability filtering with a 32-device cap, a bounded dispatcher queue (excess synthetic input is dropped instead of growing memory), unbound keys dropped before dispatch, no key logs and no device names exposed in status/UI/debug, and a 2 s rescan that picks up hot-plugged keyboards, releases unplugged ones and retries a reader that exited on a transient error. If evdev is unavailable, it falls back to X11 `XGrabKey` (X11 sessions only), where the connection socket and a wake socket are polled with zero idle wakeups, grab errors are reported instead of leaving a dead listener, and server autorepeat is filtered so a held key plays once. Hotkeys work while bubu is unfocused.
- **Application routing** — lists other apps that are playing audio or using a microphone and lets you attach/detach them:
  - attach a microphone user → old mic links are removed and it records the bubu virtual microphone instead (detaching restores the real mic links/default source);
  - attach a playback app → its old output links are removed and it is mixed exclusively into the virtual mic sink (detaching restores the previous/default sink links on PipeWire, or moves it back on PulseAudio);
  *Allow multiple output apps* limits playback attachments to one when unchecked.
- **UI** — grid/list library views with a visible, draggable scrollbar whose transparent trough matches the panel background exactly; a gear button in the header shows/hides the settings sidebar to reclaim width; the sidebar panel spans the full window height and has its own scrollbar, holding both Settings and the Applications list. Toolbar and sound actions are compact icon buttons with tooltips and aria-labels: folder/files, clear library, refresh, list/grid view, stop all, bind, clear hotkey and stop. **Seven theme families** — Default (green/gold from the app icon), iOS, Cyberpunk, Catppuccin, Gruvbox, Windows 10 and Windows 11 — are selectable from a palette dropdown (keyboard navigable with arrows/Home/End/Esc), and **every family has both a dark and a light palette** selected solely by the sun/moon button next to the gear. Configs from older versions that stored `theme: "dark"`/`"light"` migrate automatically to `theme: "default"` plus `mode: dark`/`light`. All palettes drive CSS variables including scrollbars and volume sliders. The footer shows both the active backend (`Backend: PipeWire` / `PulseAudio`) and hotkey type (`Hotkeys: evdev` / `x11`) without device listing. The **audio backend dropdown** is a themed custom menu with an equalizer glyph, rotating chevron, descriptions and keyboard navigation (arrows/Home/End/Enter/Esc); selecting a different preference opens a themed **Restart bubu?** confirmation modal (focus-trapped, Esc = Later, buttons disabled while restarting), and declining leaves a clickable *Restart bubu to apply …* hint. Motion uses trimmed transitions.dev tokens with one-shot transform/opacity/color transitions only: sidebar reveal, palette/backend menu scale/fade, modal fade + dialog rise, toast fly/fade, view-switch fade, button press/hover, checkbox pop and playing-dot pop; the sidebar grid change is not animated (no per-frame layout recalculation), nothing loops indefinitely, and `prefers-reduced-motion` zeroes durations. The webview right-click menu is blocked and DevTools is disabled.
- **Debug report** — when *Debug (allow text export)* is enabled, **Export debug info** writes a mode-0600 text report (symlinks/FIFOs rejected) with version/build/profile, process uptime/exe, session and WebKit/NVIDIA flags, runtime socket presence, tool versions (`pactl`, `pipewire`, `wireplumber`), bubu + WebKit helper process RSS/PSS/Private_Dirty tree, config/library/cache summaries, settings, configured vs startup backend preference, backend engine diagnostics (PipeWire node/link/stream counts or PulseAudio module IDs/player threads/mixer state), filtered `pactl info`, hotkey counts, every sound's duration/file size/cache state/hotkey/playing flag, now-playing entries and application routing state.
- **Tray** — *Minimize to tray* hides on close; tray icon (StatusNotifierItem via `ksni`) has Show/Quit. Closing without that option exits normally.
- **Resource tuning** — WebKitGTK runs incognito (no cache/cookie disk writes), WebGL off, JavaScriptCore JIT off (`JSC_useJIT=0`; measured ~18 MiB less WebProcess PSS, also removes executable JIT pages), DMA-BUF disabled on NVIDIA (known blank-window/VRAM-leak path) while kept on Intel/AMD, and the *Hardware acceleration* checkbox switches to pure software WebKit compositing at the next start. Memory is bounded: 32 MiB PCM cache, 64 MiB active in-memory voices, and at most 4 streaming voices (each a fixed 2 s ring, ~768 KiB) instead of full PCM for long clips; clips >30 s are never preloaded. PulseAudio players sleep when idle; the apps panel polls only while the window is focused (5 s, single `pactl -f json list`, no re-render when unchanged) and volume drags coalesce to one IPC call per frame. GTK overlay scrolling is disabled so scrollbars stay visible/draggable. PipeWire idle streams pause after ~1 s. No animations loop indefinitely; the theme menu is kept mounted but `inert` while closed and no `will-change` layers are pinned. Release profile uses `opt-level = "s"`, LTO, single codegen unit, `panic = "abort"`, stripped binary.

## Requirements

Runtime:

- Linux with PipeWire (1.6+ tested) or PulseAudio plus `pactl` (`pulseaudio-utils` / `libpulse`)
- GTK 3 and WebKitGTK 4.1
- For global hotkeys: read access to `/dev/input/event*` (kernel permission; often granted by udev/logind session ACLs or `input` group membership). bubu needs no root helper, no systemd service and no device writes; without read access it reports the hotkey backend as unavailable.

Build (Arch names): `base-devel rust nodejs npm webkit2gtk-4.1 libsoup3 libpipewire libpulse pkgconf clang` (add `libayatana-appindicator` only when building Tauri `.deb`/`.rpm` bundles; Tauri's CLI probes appindicator even though bubu uses `linux-ksni`). Other distros need the equivalent WebKitGTK 4.1, GTK 3, libsoup 3, libpulse and libpipewire development packages. The verified release baseline is Ubuntu 24.04 (Node 22+, Rust 1.101); Ubuntu 22.04/Debian 12 ship PipeWire headers too old for the current `pipewire`/`libspa` crates. Prebuilt release binaries require glibc 2.39+ (Ubuntu 24.04+, Debian 13+, Fedora 40+, current Arch); build from source on older systems.

## Build & run

Install frontend dependencies once: `npm ci` (uses the committed lockfile).

**Optimized production binary** (recommended for daily use; this is the release build):

```bash
npx tauri build --no-bundle
./src-tauri/target/release/bubu
```

`--no-bundle` writes the self-contained optimized binary (`opt-level = "s"`, LTO, one codegen unit, `panic = "abort"`, stripped). Without `--no-bundle`, Tauri also builds the Linux bundles configured in `tauri.conf.json`: `.deb`, `.rpm` and `.AppImage` under `src-tauri/target/release/bundle/`. Use `npx tauri build --bundles deb` (or `rpm`, `appimage`) to build one; the first AppImage build downloads Tauri's Linux tools. For a release AppImage run `packaging/appimage/add-host-fallbacks.sh` after the Tauri build: it adds fallback copies of the excludelist libraries (`libpipewire`, `libfribidi`, `libharfbuzz`, `libfreetype`, `libfontconfig`) loaded only when missing on the host, bundles `pactl`, and repackages the AppDir. Release artifacts are built on Ubuntu 24.04 (glibc 2.39). See [docs/PACKAGING.md](docs/PACKAGING.md) for package contents, install paths, Flatpak, AUR, verified-build notes, and the GitHub release flow.

**Debug build** — for development and reproducing issues before touching release behavior:

```bash
npm run tauri dev          # dev server + debug build
npx tauri build --debug --no-bundle
./src-tauri/target/debug/bubu
```

Checks:

```bash
npm run check              # svelte-check (0 errors/warnings)
npm run build              # Vite production build of the frontend
cd src-tauri && cargo test # 52 unit tests (streaming/ring/early-EOF/cancel/stall, 10-min cap, mixer bounds, PCM cache, tracker, key map, folder walk, symlink/config/report hardening, timeout runner, routing, Flatpak normalization, diagnostics…)
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

## Usage

1. Start bubu. The footer shows the active backend (`Backend: PipeWire` or `PulseAudio`) and the hotkey listener type (`Hotkeys: evdev`/`x11`); backend failures appear in a banner.
2. Select **bubu Virtual Microphone** as the microphone in your voice app (or attach that app from *Settings → Applications*).
3. Add sounds with **FOLDER** (pick a folder; supported audio files inside it are imported recursively), **FILES**, or drag & drop. Click a card to play it. **FOLDER** opens a native folder chooser, never Dolphin/`xdg-open`.
4. Click **BIND** on a card and press any key; press it anywhere to play. **STOP HOTKEY** does the same for stopping everything. Keys are single keys (no combos), stored by physical key code so they work on any layout.
5. In voice apps, attach the app from *Settings → Applications → Microphone users* to swap its input to the virtual mic; detach restores your real mic. For example, starting `parec` from a terminal shows up as `parec` and can be attached/detached for testing.
6. Click the gear button in the header to hide or show the Settings sidebar; the library widens when it is hidden. Both the library and the sidebar have visible scrollbars for large libraries/short windows. Use the trash icon to clear all imported sounds (with confirmation) and the refresh icon to pick up externally added, deleted or replaced library files. The palette button opens the theme dropdown (Default, iOS, Cyberpunk, Catppuccin, Gruvbox, Windows 10/11); the sun/moon button toggles dark/light for whichever theme is active. The audio backend dropdown prompts **Restart bubu?** when changed; choose **Later** to keep the saved choice and use the gold *Restart bubu to apply …* hint when ready, or **Restart now** to reload on the new backend.
7. Enable **Debug (allow text export)** in Settings and click **Export debug info** to save a detailed troubleshooting report; no network access is involved.

Files and settings:

- Library: `~/.local/share/bubu/library`
- Config: `~/.config/bubu/config.json` (atomic writes)
- Virtual devices: sink `bubu_sink`, mic `bubu_mic` (PulseAudio fallback mic source is `bubu_sink.monitor` if `module-remap-source` is unavailable)

## Architecture

```
src/                       Svelte 5 (runes) + TypeScript UI
  main.ts                  mounts Svelte, blocks the webview context menu
  App.svelte               state, events, dialogs, drag & drop, key capture, settings show/hide
  lib/api.ts               typed invoke wrappers
  lib/components/          SoundItem, SettingsPanel (embeds AppsPanel), AppsPanel, BackendSelect
src-tauri/src/
  main.rs                  Tauri setup, tray, window close-to-tray, signal shutdown
  webkit.rs                WebKitGTK/GTK env tuning before GTK init (incognito, GPU flags, visible scrollbars)
  state.rs                 AppState: library, bounded folder walk, PCM cache, backend, tracker, hotkeys, debug report
  diagnostics.rs           read-only environment/process/tool diagnostics for the debug report
  config.rs                Settings/Config JSON
  commands.rs              Tauri IPC commands
  audio/decode.rs          Symphonia streaming decode/resample → buffered short clips or 2 s ring streams
  audio/mixer.rs           voice pool mixer (memory + streaming voices, per-target cursors, clip, retire)
  audio/tracker.rs         now-playing tracker + UI events
  backend/mod.rs           backend trait, detection, start
  backend/pipewire.rs      native PipeWire engine (sink/mic, streams, registry, links)
  backend/pulse.rs         PulseAudio engine (pactl modules/routing + pa_simple players)
  hotkeys/keymap.rs        W3C code ↔ evdev code table + labels
  hotkeys/evdev.rs         read-only keyboard listener
  hotkeys/x11.rs           XGrabKey fallback
  hotkeys/mod.rs           binding state + listener selection
packaging/                 desktop entry, AppStream metainfo, AppImage fallback script, Flatpak manifest+sources, AUR PKGBUILD
docs/PACKAGING.md          verified packaging/test notes: deb/rpm/AppImage, Flatpak, AUR, releases
```

Design choices worth knowing:

- **Latency path**: hotkey → evdev `poll(2)` thread (filters unbound keys) → bounded channel → single dispatcher thread → `AppState::play_sound` (serialised via a playback mutex; short-clip PCM cached in a 32 MiB LRU) → backend command channel/mixer callback. No frontend round-trip and no event serialisation on the hotkey path. Long clips (>30 s) open a streaming decoder thread, prefill ~43 ms (wait capped at 60 ms), and keep filling a 2 s ring off the audio callback; a cold short clip decodes off the Tauri main thread. PipeWire renders `pw_buffer.requested` frames (256/1024 depending on graph) instead of the full mapped buffer; PulseAudio uses 256-frame writes, a 20 ms target buffer and parks on a condvar when idle. All playback/settings/config mutations are serialised to avoid out-of-order UI patches and rollback clobbering; the frontend also queues full-settings IPC in click order.
- **PipeWire routing**: each attachment is a tracked set of `link-factory` links. Recording attachments first destroy links feeding the app and then feed it `bubu_mic` outputs; playback attachments destroy the app's outgoing links and feed the virtual sink, remembering previous destination ports. Detaching restores real-mic links or the remembered/default sink links. Repeating attach/detach is idempotent; if the app restarts (new node id), attachments reset.
- **PulseAudio routing**: uses `pactl move-sink-input` / `move-source-output` on stable sink/source names; loopback and detach query the live physical default source/sink instead of a stale startup snapshot (monitor sources are excluded). bubu's own streams are named `bubu` and filtered from the app list. App polling uses one `pactl -f json list` snapshot instead of four subprocesses. **Every `pactl` call has a 3 s timeout** implemented by a process-group kill + reaping wrapper with pipe-draining reader threads and a 4 MiB output cap, so a wedged/absent daemon cannot hang startup, app scans, settings or shutdown.
- **Offline/security**: CSP restricts content to `self` (+ `data:`/`blob:` images); no HTTP client in the dependency tree (Tauri built with `default-features = false` minus unused features); window launches incognito so WebKit writes no cache. The webview context menu is blocked in `main.ts`, browser shortcuts (DevTools, reload, view-source, print, save) are blocked in `App.svelte`, DevTools is disabled in `tauri.conf.json`, and folder import uses the native dialog plugin with a bounded, symlink-free walk — no `xdg-open`/file-manager subprocess exists in the app. Decoding enforces the 10-minute duration ceiling and packet/pending/ring ceilings with checked arithmetic and fallible allocation so a damaged or huge file cannot OOM-abort the app; PipeWire link rewiring rolls back links already destroyed if a later destroy fails. Config reads are size/regular-file bounded (`O_NOFOLLOW`), config writes use a unique 0600 temp file + atomic rename, imports cap source size and reserve destinations with `create_new`/`O_NOFOLLOW`, debug export requires the settings toggle and writes only to an fstat-validated regular file opened with `O_NOFOLLOW | O_NONBLOCK` and mode 0600, and SIGTERM/SIGINT shut down the audio backend cleanly.

## Known limits

- Global hotkeys are single keys; modifier chords and multi-key PTT are not implemented. The *PTT (push-to-talk)* row from the mock-up was deliberately left out rather than faked.
- **Wayland hotkeys decision**: bubu stays with hardened evdev rather than adding an XDG `GlobalShortcuts` portal backend. Research on Plasma 6/KDE portal showed the portal requires an interactive consent dialog per session, treats `preferred_trigger` as advisory (KDE may store the default inactive until accepted), represents triggers as XDG accelerator strings rather than arbitrary physical single keys, varies across desktops, and needs an async D-Bus stack; bubu's core UX is instant in-app binding of any physical key. evdev works uniformly on Wayland and X11 without a compositor dialog; the portal remains a possible opt-in fallback for sessions that deny evdev access. Without read access to `/dev/input/event*` and outside X11, hotkeys are unavailable because the kernel permission cannot be bypassed without a privileged helper or portal approval.
- Attachments are tied to the app's current PipeWire node / PulseAudio stream index; restarting the app requires re-attaching.
- Soundboard clips longer than 10 minutes are rejected. Clips up to 30 s preload within the 32 MiB PCM cache; longer clips stream from disk through bounded 2 s ring buffers with at most four overlapping streams (a fifth replaces the oldest streaming voice). First-play streaming latency includes header open + a small (~43 ms) prefill wait capped at 60 ms; a corrupt stream stops and reports instead of silently truncating.
- On NVIDIA, hardware acceleration keeps WebKit's shared-memory compositing path (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) because WebKitGTK's DMA-BUF path is unreliable there; Intel/AMD keep the DMA-BUF path. The UI checkbox forces full software rendering at the next launch.
- PulseAudio backend requires `pactl` at runtime (`pulseaudio-utils` on Debian/Ubuntu/Fedora, `libpulse` on Arch; AppImage bundles it); each invocation times out after 3 s and is killed as a process group.
- Native PipeWire is intentionally unavailable inside the Flatpak sandbox (`Auto` and `PulseAudio` work); this avoids requesting `--filesystem=xdg-run/pipewire-0`, which grants access to the entire PipeWire graph.
- The AppImage bundles fallback copies of excludelist libraries (`libpipewire`, `libfribidi`, `libharfbuzz`, `libfreetype`, `libfontconfig`) that load only if missing on the host, plus `pactl`. Host glibc, GPU/EGL/OpenGL drivers and X11/Wayland display libraries are still required (AppImage excludelist).
- Folder import accepts at most 500 audio files, depth 8 and 1000 directories per pick; larger trees return an explanatory error instead of stalling the UI.
- Decoded streams are capped at 10 minutes; long clips are stream-validated at import (CPU only, memory bounded) and validated files are fully decoded before being accepted, so broken files never enter the library. Imported source files over 1 GiB are rejected. **REFRESH** invalidates cached PCM so externally replaced files are re-read and re-probed.

## License

bubu is released under the MIT license; see [LICENSE](LICENSE).
