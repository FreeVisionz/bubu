# bubu

![image](https://github.com/FreeVisionz/bubu/blob/6dd655b6c87e7cae5b3d470b48aa42da2fa10128/assets/128x128.png)

bubu (pronounced "booboo") is an offline Linux soundboard with a virtual microphone, built with a Rust/Tauri 2 backend and a Svelte 5 + Vite frontend. It supports both PipeWire and PulseAudio and runs on Wayland and X11

## Core Purpose

Play sounds into a virtual microphone so apps like Discord, games, and voice chats hear them, while you still hear them locally. Everything works without a network connection — no update checks, web fonts, CDNs, or telemetry.

## Download

Release binaries are on the [v0.1.0 release page](https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0): `.deb` (tested on Ubuntu 24.04; Debian 13+ expected), `.rpm` (tested on Fedora 41), `.AppImage`, single-file Flatpak bundle (GNOME Platform 51 runtime) and an Arch package built with the AUR recipe. Every asset was installed/launched and tested before upload; see [docs/PACKAGING.md](docs/PACKAGING.md#verified-builds-v010).

## Features

- **Virtual microphone** — creates `bubu Virtual Sink`, `bubu Virtual Microphone`, and a mic loopback that mixes your real voice + soundboard audio. Toggle "Microphone in virtual mic" to pass voice through or send sounds only.

- **Two auto-detected backends** — native PipeWire (via the `pipewire` crate) or PulseAudio (`pactl` + `libpulse-simple`). Selectable in Settings; switching prompts a "Restart bubu?" modal.

- **Audio engine** — Symphonia decodes mp3, wav, aiff, caf, flac, ogg/vorbis, opus, mka/mkv, m4a/aac, alac, webm. Clips up to 10 minutes accepted. Short clips (≤30 s) decode into a bounded 32 MiB LRU PCM cache for instant hotkeys; longer clips stream through a 2-second ring buffer (~768 KiB per voice), with at most four streaming voices and 64 MiB active-voice cap.

- **Sound library** — toolbar icon buttons add files/folders, clear, refresh, switch grid/list, stop all. Folder import recurses up to depth 8, capped at 1000 directories / 500 audio files; skips hidden entries and symlinks. Files are copied to `~/.local/share/bubu/library`.

- **Global hotkeys** — bind any single physical key to a sound or STOP ALL. Reads `/dev/input/event*` read-only via evdev on both Wayland and X11 (no device grabbing). Hardened: no key logs, no device names exposed, bounded dispatcher queue, 2 s rescan for hot-plugged keyboards. Falls back to X11 `XGrabKey` if evdev is unavailable.

- **Application routing** — lists apps playing audio or using a mic and lets you attach/detach them. Attaching a mic user swaps its input to the virtual mic; attaching a playback app mixes it exclusively into the virtual sink.

- **UI** — grid/list library views, collapsible settings sidebar, seven theme families (Default, iOS, Cyberpunk, Catppuccin, Gruvbox, Windows 10/11), each with dark and light palettes. Footer shows active backend and hotkey type. Reduced-motion support.

- **Debug report** — "Export debug info" writes a mode-0600 text report with version, process stats, tool versions, config/library summaries, and backend diagnostics.

- **Tray** — minimize-to-tray via StatusNotifierItem (`ksni`), with Show/Quit.

- **Resource tuning** — WebKitGTK runs incognito, WebGL off, JSC JIT off, DMA-BUF disabled on NVIDIA. Bounded memory: 32 MiB PCM cache, 64 MiB active voices, max 4 streaming voices. Release profile uses `opt-level = "s"`, LTO, single codegen unit, `panic = "abort"`, stripped binary.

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

## Files and settings:

- Library: `~/.local/share/bubu/library`
- Config: `~/.config/bubu/config.json` (atomic writes)
- Virtual devices: sink `bubu_sink`, mic `bubu_mic` (PulseAudio fallback mic source is `bubu_sink.monitor` if `module-remap-source` is unavailable)

## Project Layout

```
src/                       Svelte 5 (runes) + TypeScript UI
  main.ts                  mounts Svelte, blocks the webview context menu
  App.svelte               state, events, dialogs, drag & drop, key capture, settings
  lib/api.ts               typed invoke wrappers
  lib/components/          SoundItem, SettingsPanel, AppsPanel, BackendSelect
src-tauri/src/
  main.rs                  Tauri setup, tray, window close-to-tray, signal shutdown
  webkit.rs                WebKitGTK/GTK env tuning before GTK init
  state.rs                 AppState: library, folder walk, PCM cache, backend, tracker
  diagnostics.rs           read-only environment/process/tool diagnostics
  config.rs                Settings/Config JSON
  commands.rs              Tauri IPC commands
  audio/decode.rs          Symphonia streaming decode/resample
  audio/mixer.rs           voice pool mixer (memory + streaming voices)
  audio/tracker.rs         now-playing tracker + UI events
  backend/mod.rs           backend trait, detection, start
  backend/pipewire.rs      native PipeWire engine
  backend/pulse.rs         PulseAudio engine (pactl + libpulse-simple)
  hotkeys/keymap.rs        W3C code <-> evdev code table + labels
  hotkeys/evdev.rs         read-only keyboard listener
  hotkeys/x11.rs           XGrabKey fallback
  hotkeys/mod.rs           binding state + listener selection
packaging/                 desktop entry, AppStream metainfo, AppImage script, Flatpak, AUR
docs/PACKAGING.md          verified packaging/test notes
```

Design choices worth knowing:

- **Latency path**: hotkey → evdev `poll(2)` thread (filters unbound keys) → bounded channel → single dispatcher thread → `AppState::play_sound` (serialised via a playback mutex; short-clip PCM cached in a 32 MiB LRU) → backend command channel/mixer callback. No frontend round-trip and no event serialisation on the hotkey path. Long clips (>30 s) open a streaming decoder thread, prefill ~43 ms (wait capped at 60 ms), and keep filling a 2 s ring off the audio callback; a cold short clip decodes off the Tauri main thread. PipeWire renders `pw_buffer.requested` frames (256/1024 depending on graph) instead of the full mapped buffer; PulseAudio uses 256-frame writes, a 20 ms target buffer and parks on a condvar when idle. All playback/settings/config mutations are serialised to avoid out-of-order UI patches and rollback clobbering; the frontend also queues full-settings IPC in click order.
- **PipeWire routing**: each attachment is a tracked set of `link-factory` links. Recording attachments first destroy links feeding the app and then feed it `bubu_mic` outputs; playback attachments destroy the app's outgoing links and feed the virtual sink, remembering previous destination ports. Detaching restores real-mic links or the remembered/default sink links. Repeating attach/detach is idempotent; if the app restarts (new node id), attachments reset.
- **PulseAudio routing**: uses `pactl move-sink-input` / `move-source-output` on stable sink/source names; loopback and detach query the live physical default source/sink instead of a stale startup snapshot (monitor sources are excluded). bubu's own streams are named `bubu` and filtered from the app list. App polling uses one `pactl -f json list` snapshot instead of four subprocesses. **Every `pactl` call has a 3 s timeout** implemented by a process-group kill + reaping wrapper with pipe-draining reader threads and a 4 MiB output cap, so a wedged/absent daemon cannot hang startup, app scans, settings or shutdown.
- **Offline/security**: CSP restricts content to `self` (+ `data:`/`blob:` images); no HTTP client in the dependency tree (Tauri built with `default-features = false` minus unused features); window launches incognito so WebKit writes no cache. The webview context menu is blocked in `main.ts`, browser shortcuts (DevTools, reload, view-source, print, save) are blocked in `App.svelte`, DevTools is disabled in `tauri.conf.json`, and folder import uses the native dialog plugin with a bounded, symlink-free walk — no `xdg-open`/file-manager subprocess exists in the app. Decoding enforces the 10-minute duration ceiling and packet/pending/ring ceilings with checked arithmetic and fallible allocation so a damaged or huge file cannot OOM-abort the app; PipeWire link rewiring rolls back links already destroyed if a later destroy fails. Config reads are size/regular-file bounded (`O_NOFOLLOW`), config writes use a unique 0600 temp file + atomic rename, imports cap source size and reserve destinations with `create_new`/`O_NOFOLLOW`, debug export requires the settings toggle and writes only to an fstat-validated regular file opened with `O_NOFOLLOW | O_NONBLOCK` and mode 0600, and SIGTERM/SIGINT shut down the audio backend cleanly.

## Known limits

- **Hotkeys** are single keys only (no `modifier chords` or `multi-key PTT`).

- **Wayland hotkeys** use hardened evdev rather than an XDG `GlobalShortcuts` portal backend.

- Attachments are tied to the app's current PipeWire node / PulseAudio stream index; restarting the app requires re-attaching.

- **Clips** longer than 10 minutes are rejected.

- Native PipeWire is intentionally unavailable inside the Flatpak sandbox.

- On NVIDIA, hardware acceleration keeps WebKit's shared-memory compositing path.

- **Folder import caps**: 500 audio files, depth 8, 1000 directories per pick.

## License

bubu is released under the MIT license; see [LICENSE](LICENSE).
