# Linux packaging

This is the packaging reference for bubu. The Tauri configuration already
builds Debian, RPM and AppImage bundles; Flatpak/Flathub and AUR need the extra
files and steps below. Research is based on the Tauri 2.13 documentation,
Flatpak documentation, and Arch package/AUR guidelines (links at the end).

## Quick reference

| Target | Tool | Command | Output in `src-tauri/target/release/bundle/` |
| --- | --- | --- | --- |
| Debian | Tauri bundler | `npx tauri build --bundles deb` | `deb/bubu_0.1.0_amd64.deb` |
| RPM | Tauri bundler | `npx tauri build --bundles rpm` | `rpm/bubu-0.1.0-1.x86_64.rpm` |
| AppImage | Tauri bundler + linuxdeploy | `npx tauri build --bundles appimage` | `appimage/bubu_0.1.0_amd64.AppImage` |
| Flatpak | `flatpak-builder` + manifest | see below | local repo / Flathub PR |
| AUR | `makepkg` + PKGBUILD | see below | `bubu-0.1.0-1-x86_64.pkg.tar.zst` |

`bundle.targets` in `src-tauri/tauri.conf.json` lists `deb`, `rpm` and
`appimage`; `--bundles <target>` selects one target, and `--no-bundle` builds
only the single optimized binary. Ubuntu 22.04/Debian 12 are recommended build
baselines: building on a newer distribution raises the minimum glibc version
and makes packages fail on older systems with errors such as
`GLIBC_2.xx not found` (Tauri Debian/RPM docs and AppImage best practices).
Artifacts built on the current Arch/CachyOS host (glibc 2.44) are only useful
for testing on similarly recent systems. Use a Debian 12 / Ubuntu 22.04
container or CI runner for downloadable release artifacts.

First build, or after changing pack metadata:

```bash
npm ci
npx tauri build --no-bundle          # optional: binary only
npx tauri build --bundles deb,rpm,appimage
```

The first AppImage build downloads `linuxdeploy`, `linuxdeploy-plugin-appimage`
and `AppRun` into `src-tauri/target/release/bundle/appimage/tools/` and the
Tauri cache. Network is needed for that download only; the application itself
stays offline at runtime. `bundle.linux.appimage.bundleMediaFramework` is
`false`: bubu decodes audio with Symphonia and Rust, not GStreamer, so the
GStreamer plugin bundle is not needed. The AppImage still bundles WebKitGTK
and GTK libraries; observed size on this host was about 116 MiB.

### Install paths

| Content | Debian / RPM / AppImage | Flatpak |
| --- | --- | --- |
| Executable | `/usr/bin/bubu` | `/app/bin/bubu` |
| Desktop entry | `/usr/share/applications/bubu.desktop` | `/app/share/applications/io.github.freevisionz.bubu.desktop` |
| Icons | `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/bubu.png` | `/app/share/icons/hicolor/<size>/apps/io.github.freevisionz.bubu.png` |
| AppStream metadata | optional; `/usr/share/metainfo/<id>.metainfo.xml` | `/app/share/metainfo/io.github.freevisionz.bubu.metainfo.xml` |
| License | deb: `/usr/share/doc/bubu/copyright`; rpm/AppImage: `/usr/share/licenses/bubu/LICENSE` | `/app/share/licenses/bubu/LICENSE` |
| Runtime data | `~/.config/bubu/config.json`, `~/.local/share/bubu/library/` | Flatpak maps these under `~/.var/app/<app-id>/` |

The repository includes `packaging/bubu.desktop` and
`packaging/io.github.freevisionz.bubu.metainfo.xml`. Both pass
`desktop-file-validate` and `appstreamcli validate --no-net`. Tauri generates
its own desktop file/icons for deb/rpm/AppImage; the repository files are used
by Flatpak and the AUR package so every format has the same entry.

### Library dependencies

The release binary links these shared libraries (verified with `readelf -d`):

`libwebkit2gtk-4.1`, `libjavascriptcoregtk-4.1`, `libsoup-3.0`, `libgtk-3`,
`libgdk-3`, `libgdk_pixbuf-2.0`, `libcairo`, `libgio-2.0`, `libglib-2.0`,
`libgobject-2.0`, `libpipewire-0.3`, `libpulse-simple`, `libpulse`, plus libc
and libgcc.

- Tauri automatically adds `libwebkit2gtk-4.1-0` and `libgtk-3-0` to `.deb`,
  and the corresponding soname requires to `.rpm`. Because the Cargo feature
  `tray-icon` is enabled, Tauri also adds `libayatana-appindicator3-1` to the
  deb (and the appindicator soname to RPM) even though bubu uses `linux-ksni`
  (pure DBus StatusNotifierItem) and the binary does not link libappindicator.
  It is harmless; a repacked package (such as the AUR package below) can omit
  it.
- `tauri.conf.json` adds the remaining direct runtime dependencies:
  deb: `libpulse0`, `libpipewire-0.3-0 | libpipewire-0.3-0t64`,
  `libsoup-3.0-0`; rpm: `libpulse-simple.so.0()(64bit)`,
  `libpipewire-0.3.so.0()(64bit)`, `libsoup-3.0.so.0()(64bit)`.
- `pactl` is shipped by `libpulse` on Arch and by `libpulse0` on Debian. It is
  required at runtime only by the PulseAudio backend (and diagnostics).
- Packaging never grants access to `/dev/input` or adds the user to the
  `input` group. Global hotkeys still need read access to `/dev/input/event*`
  (logind session ACL or an `input` group membership); without it, bubu reports
  the hotkey backend as unavailable.

## Debian (`.deb`)

`npx tauri build --bundles deb` produced a 3.16 MiB package on this host
without `dpkg-deb` (the Tauri bundler is pure Rust). Verified contents:

- `/usr/bin/bubu`
- `/usr/share/applications/bubu.desktop`
- `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/bubu.png`
- `/usr/share/doc/bubu/copyright` (from the `deb.files` mapping to `LICENSE`)
- `/usr/lib/bubu/gstreamer-1.0/libgsttauriasset.so` (Tauri asset plugin that
  Tauri includes in its Linux bundles even with `bundleMediaFramework: false`)

Install and inspect:

```bash
sudo apt install ./src-tauri/target/release/bundle/deb/bubu_0.1.0_amd64.deb
dpkg-deb -I src-tauri/target/release/bundle/deb/bubu_0.1.0_amd64.deb
dpkg-deb -c src-tauri/target/release/bundle/deb/bubu_0.1.0_amd64.deb
```

Package metadata lives in `src-tauri/tauri.conf.json > bundle` (`publisher`,
`homepage`, `license`, `category`, `shortDescription`, `longDescription`).
Distro naming: the binary ships as `/usr/bin/bubu`; the application identifier
is `com.bubu.soundboard` and the desktop file is `bubu.desktop`.

## RPM (`.rpm`)

`npx tauri build --bundles rpm` produced
`src-tauri/target/release/bundle/rpm/bubu-0.1.0-1.x86_64.rpm` (3.16 MiB) on
this host without `rpmbuild`. RPM requirements are the Tauri defaults plus the
sonames configured under `bundle.linux.rpm.depends`; the package includes the
same `/usr/bin/bubu`, desktop file and icons as Debian, plus
`/usr/share/licenses/bubu/LICENSE`.

Test on a Fedora/openSUSE machine:

```bash
sudo dnf install ./bubu-0.1.0-1.x86_64.rpm
# or: sudo zypper install ./bubu-0.1.0-1.x86_64.rpm
```

Tauri's RPM config supports `depends`, `recommends`, `provides`, `conflicts`,
`obsoletes`, `release`, `epoch`, custom `files`, desktop templates and
pre/post install/remove scripts; bubu currently sets only depends, files and
the global bundle metadata. RPM signing is optional (`rpm --addsign`) and can
be done after building.

## AppImage

`npx tauri build --bundles appimage` produced
`src-tauri/target/release/bundle/appimage/bubu_0.1.0_amd64.AppImage`
(~116 MiB on this host). The AppDir contains the executable, WebKitGTK/GTK
libraries and the desktop/icon files. AppImages are not installed into `/usr`;
users make the file executable and run it (`chmod +x`, then double-click or
`./bubu_0.1.0_amd64.AppImage`). Some distributions need FUSE 2; without it,
run with `--appimage-extract-and-run`.

AppImage runtime notes:

- It bundles its own GTK/WebKit libraries, so it does not depend on the host's
  WebKitGTK version, but it still needs a working Wayland/X11 session, a
  PipeWire or PulseAudio server, and `pactl` for the PulseAudio backend.
- Evdev hotkeys still read the host's `/dev/input/event*`, so the same host
  permission rules apply.
- There is no desktop integration step; the AppImage does not install icons or
  a `.desktop` entry unless the user extracts it or uses an AppImage launcher.
- `bundle.linux.appimage.files` includes `/usr/share/licenses/bubu/LICENSE`.
  `bundleMediaFramework` stays `false`; enabling it would add GStreamer and
  roughly 15-35 MiB for media formats bubu does not use.

## Flatpak / Flathub

Flatpak uses the app ID `io.github.freevisionz.bubu` (the GitHub-hosted naming
scheme; Tauri's own `bundle.identifier` remains `com.bubu.soundboard`).
`packaging/io.github.freevisionz.bubu.metainfo.xml` and
`packaging/bubu.desktop` are already valid; the Flatpak-specific manifest and
icons are mapped to the app ID as shown below.

Verified GNOME Platform 51 runtime contents on this machine: it ships
`webkit2gtk-4.1`, `libsoup-3.0`, `libpipewire-0.3`, `libpulse`, and
`/usr/bin/pactl`. The GNOME 51 SDK (`org.gnome.Sdk//51`) plus
`org.freedesktop.Sdk.Extension.rust-stable` and a Node extension (e.g.
`org.freedesktop.Sdk.Extension.node24`) are needed to build from source.

### Sandbox permissions and limitations

- Display/GPU: `--share=ipc`, `--socket=wayland`, `--socket=fallback-x11`,
  `--device=dri` (standard Tauri/WebKitGTK requirements).
- Audio: `--socket=pulseaudio`. On systems where PipeWire provides the Pulse
  compatibility socket, bubu's PulseAudio backend uses the runtime's `pactl`
  and the sandboxed Pulse connection. The default `Auto` mode chooses the
  PulseAudio backend inside this sandbox because `pipewire-0` is not exposed.
- Native PipeWire backend (optional): expose `--filesystem=xdg-run/pipewire-0`.
  That grants access to the entire PipeWire daemon socket, which can include
  other applications' camera/screencast nodes, so only add it if native
  PipeWire is required and Flathub reviewers accept the permission. Without
  it, selecting PipeWire in settings will fail inside Flatpak (the explicit
  preference does not fall back automatically). The safe default is the
  PulseAudio backend via `--socket=pulseaudio`.
- Hotkeys: `--device=input` exposes `/dev/input` (Flatpak 1.15.6+; stable
  1.16+). Host device permissions still apply. Without this, evdev hotkeys are
  unavailable in the sandbox. `--device=all` would also work on older Flatpak
  but grants every device node and is not appropriate for Flathub.
- Tray: `--talk-name=org.kde.StatusNotifierWatcher` for the ksni
  StatusNotifierItem. No `tray-icon` temp-directory permission is needed with
  ksni. Test the tray in the sandbox.
- No `--share=network`: the app is fully offline.

### Local test manifest

Flathub builds have no network access. Generate and commit the Cargo and npm
source snapshots next to the manifest (in the Flatpak/Flathub packaging repo,
not necessarily upstream):

```bash
# flatpak-builder-tools is https://github.com/flatpak/flatpak-builder-tools
flatpak-node-generator --no-requests-cache -o node-sources.json npm package-lock.json
python3 flatpak-builder-tools/cargo/flatpak-cargo-generator.py -o cargo-sources.json src-tauri/Cargo.lock
```

Create `io.github.freevisionz.bubu.yml` in that directory (the source tag must
exist in the public GitHub repo first):

```yaml
id: io.github.freevisionz.bubu
runtime: org.gnome.Platform
runtime-version: '51'
sdk: org.gnome.Sdk
command: bubu

finish-args:
  - --share=ipc
  - --socket=wayland
  - --socket=fallback-x11
  - --device=dri
  - --socket=pulseaudio
  - --device=input
  - --talk-name=org.kde.StatusNotifierWatcher
  # - --filesystem=xdg-run/pipewire-0 # optional native PipeWire backend; exposes the whole PipeWire graph

sdk-extensions:
  - org.freedesktop.Sdk.Extension.rust-stable
  - org.freedesktop.Sdk.Extension.node24

build-options:
  append-path: /usr/lib/sdk/rust-stable/bin:/usr/lib/sdk/node24/bin
  env:
    CARGO_HOME: /run/build/bubu/cargo-home
    XDG_CACHE_HOME: /run/build/bubu/flatpak-node/cache
    npm_config_cache: /run/build/bubu/flatpak-node/npm-cache
    npm_config_offline: 'true'

modules:
  - name: bubu
    buildsystem: simple
    sources:
      - type: git
        url: https://github.com/FreeVisionz/bubu.git
        tag: v0.1.0
      - cargo-sources.json
      - node-sources.json
    build-commands:
      - |
        mkdir -p src-tauri/.cargo
        cat > src-tauri/.cargo/config.toml <<'EOF'
        [source.crates-io]
        replace-with = "vendored-sources"

        [source.vendored-sources]
        directory = "/run/build/bubu/cargo/vendor"
        EOF
      - npm ci --offline
      - npx tauri build --no-bundle
      - install -Dm755 src-tauri/target/release/bubu /app/bin/bubu
      - install -Dm644 packaging/bubu.desktop /app/share/applications/io.github.freevisionz.bubu.desktop
      - sed -i 's/^Icon=.*/Icon=io.github.freevisionz.bubu/' /app/share/applications/io.github.freevisionz.bubu.desktop
      - install -Dm644 packaging/io.github.freevisionz.bubu.metainfo.xml /app/share/metainfo/io.github.freevisionz.bubu.metainfo.xml
      - install -Dm644 src-tauri/icons/32x32.png /app/share/icons/hicolor/32x32/apps/io.github.freevisionz.bubu.png
      - install -Dm644 src-tauri/icons/128x128.png /app/share/icons/hicolor/128x128/apps/io.github.freevisionz.bubu.png
      - install -Dm644 src-tauri/icons/128x128@2x.png /app/share/icons/hicolor/256x256@2/apps/io.github.freevisionz.bubu.png
      - install -Dm644 src-tauri/icons/icon.png /app/share/icons/hicolor/512x512/apps/io.github.freevisionz.bubu.png
      - install -Dm644 LICENSE /app/share/licenses/bubu/LICENSE
```

Build and test locally (install `org.flatpak.Builder` from Flathub first):

```bash
# Match the freedesktop SDK branch used by the GNOME SDK (25.08 for GNOME 51
# at the time of writing; check flatpak remote-ls if Flathub updates it).
flatpak install --user flathub org.flatpak.Builder org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//25.08 \
  org.freedesktop.Sdk.Extension.node24//25.08

flatpak run --user org.flatpak.Builder --force-clean --user --disable-cache \
  --repo flatpak-repo flatpak-build io.github.freevisionz.bubu.yml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest io.github.freevisionz.bubu.yml
flatpak install --user ./flatpak-repo io.github.freevisionz.bubu
flatpak run io.github.freevisionz.bubu
```

Submitting to Flathub: fork `https://github.com/flathub/flathub`, clone the
`new-pr` branch into a fork, add a directory/branch for the app containing the
manifest, generated `cargo-sources.json`/`node-sources.json`, and tests, then
open a pull request against `new-pr`. Add at least one public screenshot URL to
the metainfo before submitting; Flathub reviewers also check the sandbox
permissions above (especially `--device=input` and any PipeWire filesystem
grant) and require the app to build offline.

## AUR (Arch Linux)

AUR is separate from Tauri's built-in bundles. The AUR is not a binary host: it
stores a `PKGBUILD` (and `.SRCINFO`) per package, and users build or extract it
with an AUR helper such as `paru` or `yay`. AUR packages must be `x86_64` and
need an Arch/AUR account plus an SSH key only when publishing; testing locally
with `makepkg` needs neither.

Recommended package names:

- `bubu` — source build from a tagged GitHub release tarball (template below).
- `bubu-bin` — prebuilt binary from a GitHub Release `.deb`/tarball (the
  `-bin` suffix is required for prebuilt packages; package() extracts the
  `.deb` data with `ar x` + `tar -xf`, or installs the executable directly).
- `bubu-git` — VCS build from `git+https://github.com/FreeVisionz/bubu.git`;
  use `pkgver()` and never manually bump `pkgver` for VCS packages.

`PKGBUILD` template for `bubu` (create a `v0.1.0` tag and run `updpkgsums` to
replace the checksum placeholder before building):

```bash
# Maintainer: FreeVisionz <FreeVisionz at users dot noreply dot github dot com>
pkgname=bubu
pkgver=0.1.0
pkgrel=1
pkgdesc="Offline soundboard with a virtual microphone for PipeWire and PulseAudio"
arch=('x86_64')
url="https://github.com/FreeVisionz/bubu"
license=('MIT')
depends=(
  'cairo'
  'desktop-file-utils'
  'gdk-pixbuf2'
  'glib2'
  'gtk3'
  'hicolor-icon-theme'
  'libpipewire'
  'libpulse'
  'libsoup3'
  'webkit2gtk-4.1'
)
optdepends=(
  'pipewire: PipeWire backend'
  'pipewire-pulse: PulseAudio-compatible session for PipeWire'
  'pulseaudio: PulseAudio backend'
)
makedepends=('rust' 'nodejs' 'npm')
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=('REPLACE_WITH_SHA256')

build() {
  cd "$pkgname-$pkgver"
  npm ci
  npx tauri build --no-bundle
}

check() {
  cd "$pkgname-$pkgver"
  npm run check
  cargo test --manifest-path src-tauri/Cargo.toml --frozen
}

package() {
  cd "$pkgname-$pkgver"
  install -Dm755 src-tauri/target/release/bubu "$pkgdir/usr/bin/bubu"
  install -Dm644 packaging/bubu.desktop "$pkgdir/usr/share/applications/bubu.desktop"
  install -Dm644 packaging/io.github.freevisionz.bubu.metainfo.xml \
    "$pkgdir/usr/share/metainfo/io.github.freevisionz.bubu.metainfo.xml"
  install -Dm644 src-tauri/icons/32x32.png "$pkgdir/usr/share/icons/hicolor/32x32/apps/bubu.png"
  install -Dm644 src-tauri/icons/128x128.png "$pkgdir/usr/share/icons/hicolor/128x128/apps/bubu.png"
  install -Dm644 src-tauri/icons/128x128@2x.png "$pkgdir/usr/share/icons/hicolor/256x256@2/apps/bubu.png"
  install -Dm644 src-tauri/icons/icon.png "$pkgdir/usr/share/icons/hicolor/512x512/apps/bubu.png"
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
```

Notes:

- `npm ci` and Cargo fetch dependencies during the build; the source tag and
  lockfiles are pinned, but the build needs network access unless dependencies
  are vendored. This is common for Tauri AUR packages. `rust` provides
  `cargo` on Arch; `base-devel` supplies `pkgconf` and the linker.
- `depends` lists the runtime libraries observed with `readelf -d` (`pactl` is
  inside `libpulse`). `libayatana-appindicator` is not needed because bubu
  uses `linux-ksni`; do not copy Tauri's automatic deb dependency into AUR.
- Build artifacts and `package/` directories are handled by `makepkg`; add a
  `.gitignore` in the AUR clone for `*.pkg.tar.*`, `pkg/`, `src/`.
- Validate before publishing:

```bash
updpkgsums PKGBUILD
makepkg -si
namcap PKGBUILD
namcap bubu-*.pkg.tar.zst
shellcheck --shell=bash --exclude=SC2034,SC2154,SC2164 PKGBUILD
makepkg --printsrcinfo > .SRCINFO
```

- Publish to the AUR (requires an AUR account and SSH key configured for
  `aur.archlinux.org`):

```bash
git -c init.defaultBranch=master clone ssh://aur@aur.archlinux.org/bubu.git
# copy PKGBUILD and .SRCINFO into bubu/, plus a 0BSD LICENSE for the AUR repo
cd bubu
git add PKGBUILD .SRCINFO LICENSE
git commit -m "Initial package release: bubu 0.1.0-1"
git push origin master
```

The AUR repository needs a `LICENSE` (0BSD is recommended for PKGBUILD and
helper files), `.SRCINFO` must be regenerated whenever the PKGBUILD changes,
and updates should keep `pkgver` in sync with GitHub tags. A package in the
AUR is not the official Arch repositories; for official repos it must go
through Arch's package maintainer process.

## GitHub release flow (needed by Flatpak and AUR)

Flatpak and AUR recipes point at the public source repository. For a release:

```bash
# with main checked out and tested
git tag -a v0.1.0 -m "bubu 0.1.0"
git push origin v0.1.0

# Build downloadable artifacts on Ubuntu 22.04/Debian 12 (container or CI)
npx tauri build --bundles deb,rpm,appimage

gh release create v0.1.0 \
  src-tauri/target/release/bundle/deb/*.deb \
  src-tauri/target/release/bundle/rpm/*.rpm \
  src-tauri/target/release/bundle/appimage/*.AppImage \
  --title "bubu 0.1.0" --notes "Initial release"
```

A GitHub Release makes the AUR checksum/URL and Flatpak `url`/tag stable. The
repository is public at `https://github.com/FreeVisionz/bubu`; do not build
distributable `.deb`/AppImage artifacts on a rolling-release host if users on
older distributions need them.

## References

- Tauri distribute overview: https://v2.tauri.app/distribute/
- Tauri Debian: https://v2.tauri.app/distribute/debian/
- Tauri RPM: https://v2.tauri.app/distribute/rpm/
- Tauri AppImage: https://v2.tauri.app/distribute/appimage/
- Tauri Flathub: https://v2.tauri.app/distribute/flatpak/
- Tauri AUR: https://v2.tauri.app/distribute/aur/
- Flathub submission docs: https://docs.flathub.org/docs/for-app-authors/submission
- Flatpak sandbox permissions: https://docs.flatpak.org/en/latest/sandbox-permissions.html
- flatpak-builder-tools: https://github.com/flatpak/flatpak-builder-tools
- Arch package guidelines: https://wiki.archlinux.org/title/Arch_package_guidelines
- AUR submission guidelines: https://wiki.archlinux.org/title/AUR_submission_guidelines
- AppImage best practices: https://docs.appimage.org/reference/best-practices.html
