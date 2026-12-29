# Linux packaging

Packaging reference for bubu: Debian, RPM, AppImage, Flatpak and AUR. The
Tauri configuration builds the first three; Flatpak and AUR recipes live in
`packaging/`. Release `v0.1.0` assets are published at
<https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0>.

## Quick reference

| Target | Tool | Recipe / command | Output |
| --- | --- | --- | --- |
| Debian | Tauri bundler | `npx tauri build --bundles deb` | `bubu_0.1.0_amd64.deb` (3.2 MiB) |
| RPM | Tauri bundler | `npx tauri build --bundles rpm` | `bubu-0.1.0-1.x86_64.rpm` (3.2 MiB) |
| AppImage | Tauri bundler + linuxdeploy | `npx tauri build --bundles appimage` | `bubu_0.1.0_amd64.AppImage` (79.7 MiB) |
| Flatpak | `flatpak-builder` | `packaging/flatpak/io.github.freevisionz.bubu.yml` | `io.github.freevisionz.bubu-x86_64.flatpak` (2.5 MiB) |
| AUR | `makepkg` | `packaging/aur/PKGBUILD` | `bubu-0.1.0-1-x86_64.pkg.tar.zst` (3.5 MiB) |

`bundle.targets` in `src-tauri/tauri.conf.json` lists `deb`, `rpm` and
`appimage`. `--bundles <target>` selects targets; `--no-bundle` builds only the
optimized binary.

### Build baseline

Tauri `.deb`/`.rpm`/AppImage release artifacts are built on **Ubuntu 24.04**
(glibc 2.39). The resulting binary requires `GLIBC_2.39`; installation was
tested on Ubuntu 24.04 and Fedora 41, and Debian 13+/Fedora 40+/current
Arch/CachyOS should also work. Build from source on older distributions.

Ubuntu 22.04 / Debian 12 cannot build the current dependencies: their
`libpipewire-0.3-dev` (0.3.48) headers are too old for the `pipewire` 0.10 /
`libspa` 0.10 crates used by bubu and fail with struct-field errors in
`libspa`. Ubuntu 24.04 ships PipeWire 1.0.5 and WebKitGTK 4.1 and builds
cleanly; Debian 13 and newer Fedora/Arch releases are suitable alternatives.

Required build packages on Ubuntu 24.04 (names as installed for the verified
build):

```bash
sudo apt-get install -y build-essential pkg-config patchelf rpm cpio \
  libwebkit2gtk-4.1-dev libsoup-3.0-dev libpipewire-0.3-dev libpulse-dev \
  libgtk-3-dev libgdk-pixbuf-2.0-dev libcairo2-dev libglib2.0-dev libssl-dev \
  librsvg2-dev libayatana-appindicator3-dev libxdo-dev clang libclang-dev \
  libfuse2 desktop-file-utils
```

Node 22+ and Rust stable are required (the verified build used Node 22 and
Rust 1.101). `npm ci` uses the committed lockfiles.

```bash
npm ci
npx tauri build --bundles deb,rpm,appimage
```

### Install paths

| Content | Debian / RPM / AppImage | Flatpak |
| --- | --- | --- |
| Executable | `/usr/bin/bubu` | `/app/bin/bubu` |
| Desktop entry | `/usr/share/applications/bubu.desktop` | `/app/share/applications/io.github.freevisionz.bubu.desktop` |
| Icons | Tauri deb/rpm: `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/bubu.png`; AUR: standard `32x32`, `128x128`, `256x256`, `512x512` | `/app/share/icons/hicolor/{32x32,128x128,256x256,512x512}/apps/io.github.freevisionz.bubu.png` |
| AppStream metadata | AUR: `/usr/share/metainfo/io.github.freevisionz.bubu.metainfo.xml` | `/app/share/metainfo/io.github.freevisionz.bubu.metainfo.xml` |
| License | deb: `/usr/share/doc/bubu/copyright`; rpm/AppImage: `/usr/share/licenses/bubu/LICENSE`; AUR: `/usr/share/licenses/bubu/LICENSE` | `/app/share/licenses/bubu/LICENSE` |
| Runtime data | `~/.config/bubu/config.json`, `~/.local/share/bubu/library/` | `~/.var/app/io.github.freevisionz.bubu/config/` and `.../data/bubu/library/` |

`packaging/bubu.desktop` and `packaging/io.github.freevisionz.bubu.metainfo.xml`
are shared by Flatpak and AUR; both pass `desktop-file-validate` and
`appstreamcli validate --no-net`. Tauri generates its own desktop file and
icons for deb/rpm/AppImage.

### Library dependencies

`readelf -d` on the release binary lists these shared libraries:

- `libwebkit2gtk-4.1`, `libjavascriptcoregtk-4.1`, `libsoup-3.0` (WebKitGTK)
- `libgtk-3`, `libgdk-3`, `libgdk_pixbuf-2.0`, `libcairo`, `libgio-2.0`,
  `libglib-2.0`, `libgobject-2.0`
- `libpipewire-0.3`, `libpulse-simple`, `libpulse`
- `libc`, `libgcc_s`, `libm`

`tauri.conf.json` adds direct runtime dependencies:

- `.deb`: `libpulse0`, `libpipewire-0.3-0 | libpipewire-0.3-0t64`,
  `libsoup-3.0-0` (Tauri also adds `libwebkit2gtk-4.1-0`, `libgtk-3-0` and an
  unused `libayatana-appindicator3-1` because the `tray-icon` feature is
  enabled; bubu uses `linux-ksni`, not libappindicator)
- `.rpm`: `libpulse-simple.so.0()(64bit)`, `libpipewire-0.3.so.0()(64bit)`,
  `libsoup-3.0.so.0()(64bit)` plus Tauri defaults (`libwebkit2gtk-4.1`,
  `libgtk-3`, `libayatana-appindicator3`)

`pactl` comes from `libpulse` on Arch and `libpulse0` on Debian/Ubuntu; it is
used only by the PulseAudio backend and diagnostics. Evdev hotkeys need read
access to `/dev/input/event*` (logind ACL or `input` group); packages do not
add that access automatically (Flatpak uses `--device=input`).

## Verified builds (v0.1.0)

All five formats below were built and tested before attaching to GitHub
Releases.

| Format | Built | Test environment | Result |
| --- | --- | --- | --- |
| Debian | Ubuntu 24.04 container | Fresh Ubuntu 24.04 container (`apt install ./bubu.deb`) | Installed `bubu 0.1.0`; launched under Xvfb, window found. No audio server in container, so audio-backend banner was expected. |
| RPM | Ubuntu 24.04 container | Fresh Fedora 41 container (`dnf install ./bubu.rpm`) | Installed; `desktop-file-validate` passed; launched under Xvfb, window found. No audio server in container. |
| AppImage | Ubuntu 24.04 container | (1) Current Arch/CachyOS host under X11; (2) Ubuntu 24.04 builder container with desktop libs | (1) Launched, loaded a WAV clip, clicked playback and captured the UI in **PLAYING** state on native PipeWire; (2) Launched under Xvfb, window found. FUSE mount is unavailable in the sandbox, so `APPIMAGE_EXTRACT_AND_RUN=1` / `--appimage-extract-and-run` was used. |
| Flatpak | `flatpak-builder` 1.4.12, GNOME Platform/SDK 51 | Current host, Flatpak 1.18.6, native Wayland | Bundle installed/launched; sandbox `pactl info` succeeded and `/dev/input/event*` was visible; UI showed `Backend: PulseAudio` (Auto in sandbox), `Hotkeys: evdev`; virtual keyboard hotkey played a WAV clip (UI captured **PLAYING**). |
| AUR | Arch/CachyOS host, `makepkg 7.1.0` | Same Arch/CachyOS host from extracted package | `makepkg` built package, ran `check()` (51 tests passed), `namcap` reported only `libgcc detected and implicitly satisfied`; extracted binary launched under native Wayland with `Backend: PipeWire` and `Hotkeys: evdev`. |

Deb/RPM launch tests used `dbus-run-session` + `xvfb-run`; audio playback was
verified in AppImage, Flatpak and AUR runs where an audio server was available.

## Debian (`.deb`)

Built from tag `v0.1.0`:

- `/usr/bin/bubu`
- `/usr/share/applications/bubu.desktop`
- `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/bubu.png`
- `/usr/share/doc/bubu/copyright`
- `/usr/lib/bubu/gstreamer-1.0/libgsttauriasset.so` (Tauri asset plugin; kept
  even with `bundleMediaFramework: false`)

```bash
sudo apt install ./bubu_0.1.0_amd64.deb
dpkg-deb -I bubu_0.1.0_amd64.deb
dpkg-deb -c bubu_0.1.0_amd64.deb
```

## RPM (`.rpm`)

Built on Ubuntu 24.04 with `rpm`/`rpmbuild` installed in the build container,
`bubu-0.1.0-1.x86_64.rpm` installed cleanly and passed
`desktop-file-validate` after installation on Fedora 41.

```bash
sudo dnf install ./bubu-0.1.0-1.x86_64.rpm
# or: sudo zypper install ./bubu-0.1.0-1.x86_64.rpm
rpm -qR bubu
```

## AppImage

`bubu_0.1.0_amd64.AppImage` is an executable; no installation into `/usr` is
performed.

```bash
chmod +x bubu_0.1.0_amd64.AppImage
./bubu_0.1.0_amd64.AppImage
# Hosts without FUSE 2:
./bubu_0.1.0_amd64.AppImage --appimage-extract-and-run
```

Notes:

- The AppImage bundles WebKitGTK/GTK libraries. AppImage's standard
  excludelist omits `libpipewire-0.3.so.0`, `libfribidi.so.0` and graphics
  (`libEGL`/`libGL`) libraries, so a normal desktop stack with PipeWire is
  required on the host; a minimal container without those libraries fails to
  start. Installing `libpipewire-0.3-0`, `libgtk-3-0t64`, `libegl1` and
  `libgl1` (or a desktop environment) satisfies the test environment.
- The runtime still needs a PipeWire or PulseAudio session; `pactl` is needed
  for the PulseAudio backend. Evdev hotkeys read the host `/dev/input/event*`.
- `bundle.linux.appimage.bundleMediaFramework` is `false`: bubu decodes audio
  with Symphonia, not GStreamer. A harmless `GStreamer element appsink not
  found` message can appear on hosts without the WebKit GStreamer plugins; UI
  and audio playback work.
- `bundle.linux.appimage.files` includes `/usr/share/licenses/bubu/LICENSE`.
- There is no desktop-integration step; icons and a `.desktop` entry are only
  installed if an AppImage launcher extracts them.

## Flatpak / Flathub

App ID: `io.github.freevisionz.bubu` (GitHub-hosted naming scheme). The
verified recipe is in `packaging/flatpak/`:

- `io.github.freevisionz.bubu.yml` — manifest
- `cargo-sources.json` — generated from `src-tauri/Cargo.lock`
- `node-sources.json` — generated from `package-lock.json`

Regenerate the source snapshots when lockfiles change (using
<https://github.com/flatpak/flatpak-builder-tools>):

```bash
flatpak-node-generator --no-requests-cache \
  -o packaging/flatpak/node-sources.json npm package-lock.json
python3 flatpak-builder-tools/cargo/flatpak-cargo-generator.py \
  src-tauri/Cargo.lock -o packaging/flatpak/cargo-sources.json
```

### Extensions and build

GNOME Platform/SDK 51 is based on freedesktop SDK 26.08. With
`flatpak-builder` 1.4.12, install the Rust, Node and LLVM SDK extensions
matching the freedesktop base branch (`26.08`); without the matching branch
`flatpak-builder` reports the extension as not installed even though the
manifest uses plain extension IDs:

```bash
flatpak install --user -y flathub \
  org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08 \
  org.freedesktop.Sdk.Extension.node24//26.08 \
  org.freedesktop.Sdk.Extension.llvm23//26.08
```

`llvm23` supplies `libclang.so` for `bindgen` (needed by `pipewire-sys` /
`libspa-sys`); the manifest sets `LIBCLANG_PATH=/usr/lib/sdk/llvm23/lib`.
`rust-stable`, `node24` and `llvm23` are added to `sdk-extensions` and their
`bin` directories to `append-path`.

The manifest builds from the GitHub tag tarball (SHA-256 pinned), runs offline
(`CARGO_NET_OFFLINE=true`, `npm_config_offline=true`), builds with
`./node_modules/.bin/tauri build --no-bundle`, and installs the binary,
desktop file, icons (standard `256x256` path), AppStream metadata and license
under `/app`. Verified build and bundle export:

```bash
flatpak-builder --user --force-clean --disable-rofiles-fuse --disable-cache \
  --state-dir=/tmp/bubu-flatpak-state --repo=/tmp/bubu-flatpak-repo \
  /tmp/bubu-flatpak-build packaging/flatpak/io.github.freevisionz.bubu.yml

flatpak build-bundle \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  /tmp/bubu-flatpak-repo io.github.freevisionz.bubu-x86_64.flatpak \
  io.github.freevisionz.bubu

flatpak install --user ./io.github.freevisionz.bubu-x86_64.flatpak
flatpak run --user io.github.freevisionz.bubu
```

### Sandbox permissions and limitations

- Display/GPU: `--share=ipc`, `--socket=wayland`, `--socket=fallback-x11`,
  `--device=dri`.
- Audio: `--socket=pulseaudio`. The default `Auto` mode selects PulseAudio in
  the sandbox because `pipewire-0` is not exposed; this was verified with
  `pactl info` and UI playback.
- Optional native PipeWire backend: add
  `--filesystem=xdg-run/pipewire-0` to `finish-args`. That exposes the entire
  PipeWire daemon socket (including other apps' camera/screencast nodes);
  without it, explicitly selecting PipeWire in settings fails inside Flatpak
  (explicit preference does not auto-fall back). Keep the safer default for
  Flathub unless reviewers accept the broader permission.
- Hotkeys: `--device=input` exposes `/dev/input` (Flatpak 1.15.6+/1.16+); host
  device permissions still apply. Verified in Flatpak 1.18.6: virtual keyboard
  device was visible in the sandbox and `Num 7` hotkey played a clip.
- Tray: `--talk-name=org.kde.StatusNotifierWatcher` for ksni
  StatusNotifierItem. No `tray-icon` temp-directory permission is needed with
  ksni.
- No `--share=network`: the app stays offline.

Flathub submission (not submitted yet): fork `flathub/flathub`, use its
`new-pr` branch, add the manifest + generated source JSONs + tests, add a
public screenshot URL to the metainfo, and open a PR against `new-pr`.
Flathub builds without network; the generated `cargo-sources.json` and
`node-sources.json` are already in this repo for that review.

## AUR (Arch Linux)

Files are in `packaging/aur/`:

- `PKGBUILD` — source build from the `v0.1.0` tag tarball
- `.SRCINFO` — generated with `makepkg --printsrcinfo`
- `LICENSE` — 0BSD for the AUR packaging files (upstream bubu is MIT)

Package names: `bubu` (source, provided here), `bubu-bin` (prebuilt binary
from GitHub Release; requires `-bin` suffix) and `bubu-git` (VCS; use
`pkgver()`). `bubu` `depends` matches the libraries from `readelf -d` and
`desktop-file-utils`/`gcc-libs` were removed after `namcap` flagged them as
unneeded (`pactl` is in `libpulse`; `libayatana-appindicator` is not needed
because bubu uses `linux-ksni`). `makedepends=('rust' 'nodejs' 'npm')`, and
the build uses `./node_modules/.bin/tauri build --no-bundle`; `check()` runs
`npm run check` and `cargo test --frozen` (51 tests). The package installs
standard `256x256` icons, the desktop file, AppStream metadata and license.

Built and checked on Arch/CachyOS with `makepkg 7.1.0`:

```bash
cd packaging/aur
makepkg --printsrcinfo > .SRCINFO
SRCDEST=/path/to/sources PKGDEST=/path/to/out makepkg -f --cleanbuild --noconfirm
namcap PKGBUILD
namcap bubu-*.pkg.tar.zst
# Only remaining namcap note: "libgcc detected and implicitly satisfied".
```

The package contains `/usr/bin/bubu` (stripped), desktop entry, icons,
metainfo and `/usr/share/licenses/bubu/LICENSE`. The extracted binary was
tested on the Arch host: launched under Wayland with `Backend: PipeWire` and
`Hotkeys: evdev`.

Publishing to AUR requires an AUR account and SSH key (not done here):

```bash
git -c init.defaultBranch=master clone ssh://aur@aur.archlinux.org/bubu.git
cp packaging/aur/PKGBUILD packaging/aur/.SRCINFO packaging/aur/LICENSE bubu/
cd bubu
git add PKGBUILD .SRCINFO LICENSE
git commit -m "Initial package release: bubu 0.1.0-1"
git push origin master
```

Regenerate `.SRCINFO` whenever metadata changes and update `pkgver`/checksum
with each upstream tag (`updpkgsums PKGBUILD`). The AUR rejects packages
already in official repos and requires an `x86_64` package. The AUR package
was built locally but **not submitted**.

## GitHub release flow

Current release: <https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0>
with verified `deb`, `rpm`, `AppImage`, `.flatpak` and AUR `.pkg.tar.zst`
assets plus `SHA256SUMS`.

For future releases:

```bash
# Tag tested source, push tag
git tag -a v0.2.0 -m "bubu 0.2.0"
git push origin v0.2.0

# Build deb/rpm/AppImage on Ubuntu 24.04 (container or CI)
npx tauri build --bundles deb,rpm,appimage

# Build Flatpak and AUR package using the recipes above, test each,
# then generate SHA256SUMS and publish:
gh release create v0.2.0 \
  src-tauri/target/release/bundle/deb/*.deb \
  src-tauri/target/release/bundle/rpm/*.rpm \
  src-tauri/target/release/bundle/appimage/*.AppImage \
  io.github.freevisionz.bubu-x86_64.flatpak \
  bubu-0.2.0-1-x86_64.pkg.tar.zst \
  SHA256SUMS --title "bubu 0.2.0" --notes "…"
```

Update the Flatpak archive URL/SHA-256 and AUR source checksum when bumping
versions. Release assets must be built and tested before upload; do not ship
artifacts from a rolling host for users on older distributions.

## References

- Tauri distribute: https://v2.tauri.app/distribute/
- Tauri Debian: https://v2.tauri.app/distribute/debian/
- Tauri RPM: https://v2.tauri.app/distribute/rpm/
- Tauri AppImage: https://v2.tauri.app/distribute/appimage/
- Tauri Flathub: https://v2.tauri.app/distribute/flatpak/
- Tauri AUR: https://v2.tauri.app/distribute/aur/
- Flathub submission: https://docs.flathub.org/docs/for-app-authors/submission
- Flatpak sandbox permissions: https://docs.flatpak.org/en/latest/sandbox-permissions.html
- flatpak-builder-tools: https://github.com/flatpak/flatpak-builder-tools
- AppImage excludelist: https://github.com/AppImage/pkg2appimage/blob/master/excludelist
- Arch package guidelines: https://wiki.archlinux.org/title/Arch_package_guidelines
- AUR submission guidelines: https://wiki.archlinux.org/title/AUR_submission_guidelines
- AppImage best practices: https://docs.appimage.org/reference/best-practices.html
