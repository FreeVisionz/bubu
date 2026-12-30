# bubu

<img src="assets/128x128.png" width="112" alt="bubu app icon">

**bubu** (say "boo-boo") is an offline Linux soundboard with a virtual microphone. It plays your sounds straight into the mic your voice chat listens to — and lets you hear them too. No account, no cloud, no telemetry, no "sign in to play a funny noise."

Rust + Tauri 2 backend, Svelte 5 + Vite frontend. PipeWire or PulseAudio. Wayland or X11.

## What it does

- **Virtual microphone** — creates `bubu Virtual Sink` and `bubu Virtual Microphone`, mixing your real voice with soundboard audio. Toggle mic passthrough when you want sounds only.
- **Hotkeys** — bind any single key to a sound or *STOP ALL*. Reads `/dev/input/event*` read-only (no grabs, no root helper); falls back to X11 if evdev is unavailable.
- **App routing** — attach apps using a mic or playing audio right from Settings, so Discord, games and calls hear bubu.
- **Library** — import mp3, wav, flac, ogg/vorbis, opus, mka/mkv, m4a/aac, alac and webm files or folders; drag and drop works too. Clips up to 10 minutes.
- **UI** — grid/list views, collapsible settings, tray icon, seven theme families with dark/light modes, and tasteful transitions that respect reduced motion.
- **Quiet by design** — no network calls. WebKitGTK runs incognito; PCM cache and long-clip streaming are bounded so a soundboard should not eat your RAM.

## Download

Grab a package from the **[v0.1.0 release](https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0)**:

`.deb` (Ubuntu 24.04+ / Debian 13+) · `.rpm` (Fedora 41+) · AppImage · Flatpak (GNOME Platform 51) · Arch package

Every asset was installed, launched and audio-tested before upload. Build notes, package details and known limits live in [docs/PACKAGING.md](docs/PACKAGING.md).

## Use

1. Start bubu. Pick the backend your desktop provides — **Auto** handles the usual cases.
2. Select **bubu Virtual Microphone** in your voice app, or open the gear icon → **Applications** to attach the app.
3. Add sounds with **FILES**, **FOLDER**, or drag & drop. Click a card to play it.
4. Click **BIND** on a card and tap a key. Press it anywhere. Instant honk.
5. The sun/moon button switches light/dark; the palette button picks a theme. The gear hides the settings sidebar when you need more room.

Library lives in `~/.local/share/bubu/library`; settings in `~/.config/bubu/config.json`. If hotkeys stay silent, check that your user can read `/dev/input/event*` (usually handled by your desktop's session ACLs).

## Build

Needs Linux, Rust stable, Node 22+, and the native WebKitGTK 4.1 / GTK 3 / libsoup 3 / PipeWire / PulseAudio development packages (distro commands in [docs/PACKAGING.md](docs/PACKAGING.md)).

```bash
npm ci
npx tauri build --no-bundle
./src-tauri/target/release/bubu
```

For development: `npm run tauri dev`. Checks: `npm run check`, `npm run build`, `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`.

## Known quirks

- Hotkeys are single keys, not modifier chords. Wayland uses hardened evdev rather than a desktop portal.
- Inside Flatpak, **Auto/PulseAudio** are the backends. Native PipeWire is hidden because Flatpak only offers whole-graph access, and bubu will not ask for that.
- Attachments reset when the target app restarts.
- Clips over 10 minutes are rejected. AppImage still relies on host GL/display libraries and fonts.

## More

- [Packaging guide](docs/PACKAGING.md)
- [Contributing guide](CONTRIBUTING.md)
- [Security policy](SECURITY.md) — report vulnerabilities privately, not in a public issue
- [MIT License](LICENSE)

Made for Linux. Powered by the opposite of a subscription.
