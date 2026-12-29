# Linux packaging

Packaging reference for bubu: Debian, RPM, AppImage, Flatpak and AUR. The
Tauri configuration builds deb/rpm/AppImage; Flatpak and AUR recipes live in
`packaging/`. Release `v0.1.0` assets are published at
<https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0>.

## Quick reference

| Target | Tool | Recipe / command | Output |
| --- | --- | --- | --- |
| Debian | Tauri bundler | `npx tauri build --bundles deb` | `bubu_0.1.0_amd64.deb` (3.2 MiB) |
| RPM | Tauri bundler | `npx tauri build --bundles rpm` | `bubu-0.1.0-1.x86_64.rpm` (3.2 MiB) |
| AppImage | Tauri bundler + fallback step | `npx tauri build --bundles appimage && packaging/appimage/add-host-fallbacks.sh` | `bubu_0.1.0_amd64.AppImage` (82 MiB) |
| Flatpak | `flatpak-builder` | `packaging/flatpak/io.github.freevisionz.bubu.yml` | `io.github.freevisionz.bubu-x86_64.flatpak` (2.5 MiB) |
| AUR | `makepkg` | `packaging/aur/PKGBUILD` | `bubu-0.1.0-1-x86_64.pkg.tar.zst` (3.5 MiB) |

`bundle.targets` in `src-tauri/tauri.conf.json` lists `deb`, `rpm` and
`appimage`. `--bundles <target>` selects targets; `--no-bundle` builds only the
optimized binary.

### Build baseline

Tauri release bundles are built on **Ubuntu 24.04** (glibc 2.39). The binary
requires `GLIBC_2.39`; installation was tested on Ubuntu 24.04 and Fedora 41,
and Debian 13+/Fedora 40+/current Arch/CachyOS should also work. Build from
source on older distributions.

Ubuntu 22.04 / Debian 12 cannot build the current dependencies: their
`libpipewire-0.3-dev` (0.3.48) headers are too old for `pipewire`/`libspa`
0.10 and fail with struct-field errors. Ubuntu 24.04 ships PipeWire 1.0.5 and
WebKitGTK 4.1 and builds cleanly; Debian 13 and newer Fedora/Arch releases are
suitable alternatives.

Required Ubuntu 24.04 build packages (verified set):

```bash
sudo apt-get install -y build-essential pkg-config patchelf rpm cpio \
  libwebkit2gtk-4.1-dev libsoup-3.0-dev libpipewire-0.3-dev libpulse-dev \
  libgtk-3-dev libgdk-pixbuf-2.0-dev libcairo2-dev libglib2.0-dev libssl-dev \
  librsvg2-dev libayatana-appindicator3-dev libxdo-dev clang libclang-dev \
  libfuse2 desktop-file-utils pulseaudio-utils
```

`pulseaudio-utils` supplies `pactl` for the AppImage fallback step. Node 22+
and Rust stable are required (verified with Node 22 and Rust 1.101).

```bash
npm ci
npx tauri build --bundles deb,rpm,appimage
packaging/appimage/add-host-fallbacks.sh
```

The last command is required for release AppImages: Tauri's linuxdeploy output
excludes host libraries per the AppImage excludelist; the script makes a
minimal, fallback-only bundle (see the AppImage section).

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
`appstreamcli validate --no-net`.

### Library dependencies

`readelf -d` on the release binary lists:

- `libwebkit2gtk-4.1`, `libjavascriptcoregtk-4.1`, `libsoup-3.0`
- `libgtk-3`, `libgdk-3`, `libgdk_pixbuf-2.0`, `libcairo`, `libgio-2.0`,
  `libglib-2.0`, `libgobject-2.0`
- `libpipewire-0.3`, `libpulse-simple`, `libpulse`
- `libc`, `libgcc_s`, `libm`

`tauri.conf.json` adds direct runtime dependencies:

- `.deb`: `libpulse0`, `pulseaudio-utils`, `libpipewire-0.3-0 | libpipewire-0.3-0t64`,
  `libsoup-3.0-0`; Tauri also adds `libwebkit2gtk-4.1-0`, `libgtk-3-0` and
  `libayatana-appindicator3-1` (the last is unused because bubu uses
  `linux-ksni`).
- `.rpm`: `libpulse-simple.so.0()(64bit)`, `pulseaudio-utils`,
  `libpipewire-0.3.so.0()(64bit)`, `libsoup-3.0.so.0()(64bit)` plus Tauri
  defaults `libwebkit2gtk-4.1`, `libgtk-3`, `libayatana-appindicator3`.

`pactl` is in `libpulse` on Arch, but in `pulseaudio-utils` on Debian/Ubuntu
and Fedora; deb/rpm now depend on `pulseaudio-utils` explicitly. Native
PipeWire also needs the host PipeWire client configuration
(`/usr/share/pipewire/client.conf`, supplied by the `pipewire` package on
Ubuntu/Fedora and by `pipewire` on Arch). Systems using only PulseAudio fall
back to the PulseAudio backend and do not need that config.

Evdev hotkeys need read access to `/dev/input/event*` (logind ACL or `input`
group). Packages do not grant that access automatically; Flatpak uses
`--device=input`.

## Verified builds (v0.1.0)

All five formats below were built from tag `v0.1.0` and tested before upload.

| Format | Built | Test environment | Result |
| --- | --- | --- | --- |
| Debian | Ubuntu 24.04 container | Fresh Ubuntu 24.04 container; `apt install ./bubu.deb`; host `/run/user/1000` mounted; Xvfb/X11 | Installed `bubu 0.1.0`, `pactl` present via `pulseaudio-utils`; **both backends played** a 12.8 s WAV clip with UI captured in `PLAYING` state: native PipeWire and PulseAudio (PipeWire host config package installed in container). |
| RPM | Ubuntu 24.04 container | Fresh Fedora 41 container; `dnf install ./bubu.rpm`; host runtime dir mounted; Xvfb/X11 | Installed; `desktop-file-validate` passed; `pulseaudio-utils` pulled; **both PipeWire and PulseAudio playback** verified in UI (`PLAYING`). |
| AppImage | Ubuntu 24.04 container + fallback script | (1) Minimal Ubuntu 24.04 container with only `libegl1 libgl1 xvfb dbus` (no host PipeWire/fribidi/harfbuzz/fontconfig/pactl); (2) Arch host with PipeWire; (3) container with host PulseAudio socket and no host `pactl` | (1) Launched and window opened via fallback libraries; (2) played a WAV clip on PipeWire (`PLAYING`); (3) played via bundled `pactl` on PulseAudio (`PLAYING`) with no host `pactl`. |
| Flatpak | `flatpak-builder` 1.4.12, GNOME Platform/SDK 51 | Flatpak 1.18.6, Wayland + fallback X11 | Bundle built offline from pinned git source; installed and launched; no `--filesystem=xdg-run/pipewire-0` grant; legacy `backend: pipewire` config normalized to `Auto`; UI dropdown shows only Auto/PulseAudio; backend `PulseAudio`; virtual keyboard `Num 7` hotkey played clip (`PLAYING`); `/dev/input/event*` visible. |
| AUR | Arch/CachyOS host, `makepkg 7.1.0` | Full `makepkg` build from tag tarball; extracted package launch with PipeWire | `npm run check` + `cargo test --frozen` (**52 tests**) passed; `namcap` only reports `libgcc detected and implicitly satisfied`; extracted binary launched and played a WAV clip (`PLAYING`) on PipeWire. |

Container tests mounted the host's PipeWire/PulseAudio runtime socket so the
installed package talked to a real audio server; the deb/rpm containers had no
desktop environment and were driven under Xvfb with xdotool/xwd. `pipewire`
was installed in those containers to provide `/usr/share/pipewire/client.conf`
(the host already had a PipeWire session). Test audio nodes/modules on the host
server were cleaned up after the runs.

## Debian (`.deb`)

From tag `v0.1.0`:

- `/usr/bin/bubu`
- `/usr/share/applications/bubu.desktop`
- `/usr/share/icons/hicolor/{32x32,128x128,256x256@2,512x512}/apps/bubu.png`
- `/usr/share/doc/bubu/copyright`
- `/usr/lib/bubu/gstreamer-1.0/libgsttauriasset.so` (Tauri asset plugin)

`Depends` includes `libpulse0`, `pulseaudio-utils`,
`libpipewire-0.3-0 | libpipewire-0.3-0t64`, `libsoup-3.0-0`,
`libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libayatana-appindicator3-1`.

```bash
sudo apt install ./bubu_0.1.0_amd64.deb
dpkg-deb -I bubu_0.1.0_amd64.deb
dpkg-deb -c bubu_0.1.0_amd64.deb
```

## RPM (`.rpm`)

Built on Ubuntu 24.04 with `rpm`/`rpmbuild` and installed on Fedora 41.

```bash
sudo dnf install ./bubu-0.1.0-1.x86_64.rpm
rpm -qR bubu
```

## AppImage

The verified AppImage is rebuilt after Tauri's build by
`packaging/appimage/add-host-fallbacks.sh`:

```bash
npx tauri build --bundles appimage
packaging/appimage/add-host-fallbacks.sh
```

What the script does and why:

- AppImage's excludelist normally requires the host to provide
  `libpipewire-0.3.so.0`, `libfribidi.so.0`, `libharfbuzz.so.0`,
  `libfreetype.so.6` and `libfontconfig.so.1`. Instead of blindly bundling them
  in `usr/lib` (which would override newer host libraries), the script places a
  copy in `usr/lib/host-fallbacks/<library>/` and injects an `AppRun` hook that
  adds only the directories for libraries missing on the host (`ldconfig -p`).
  Host-provided versions always win.
- It bundles `pactl` in `/usr/bin/pactl` (plus missing non-core dependencies
  such as `libsndfile`) and prepends `/usr/bin` in `AppRun`, so the PulseAudio
  backend works on hosts without `pulseaudio-utils`.
- It repackages the AppDir with Tauri's cached `linuxdeploy-plugin-appimage`.

Remaining host requirements (from the AppImage excludelist, not bundled because
they must match the host kernel/GPU/graphics stack): glibc, EGL/OpenGL/NVIDIA
drivers, and the X11/Wayland display libraries. Font files are still provided
by the host (the fallback `libfontconfig` loads host font config when present).

```bash
chmod +x bubu_0.1.0_amd64.AppImage
./bubu_0.1.0_amd64.AppImage
# Hosts without FUSE 2:
./bubu_0.1.0_amd64.AppImage --appimage-extract-and-run
# Or: APPIMAGE_EXTRACT_AND_RUN=1 ./bubu_0.1.0_amd64.AppImage
```

`bundle.linux.appimage.bundleMediaFramework` stays `false`; bubu decodes audio
with Symphonia, not GStreamer. The `GStreamer element appsink not found` log
line is harmless. There is no desktop-integration step.

## Flatpak

App ID: `io.github.freevisionz.bubu`. Files in `packaging/flatpak/`:

- `io.github.freevisionz.bubu.yml` — manifest (pinned git tag/commit)
- `cargo-sources.json` — generated from `src-tauri/Cargo.lock`
- `node-sources.json` — generated from `package-lock.json`

Regenerate sources when lockfiles change:

```bash
flatpak-node-generator --no-requests-cache \
  -o packaging/flatpak/node-sources.json npm package-lock.json
python3 flatpak-builder-tools/cargo/flatpak-cargo-generator.py \
  src-tauri/Cargo.lock -o packaging/flatpak/cargo-sources.json
```

### Permissions: PulseAudio only, no broad PipeWire grant

Flatpak has no scoped PipeWire permission: a connected client on
`xdg-run/pipewire-0` sees and can link the whole PipeWire graph (including
other apps' camera/screencast nodes), and even `:ro` does not restrict a Unix
socket connection. The manifest therefore does **not** request
`--filesystem=xdg-run/pipewire-0`. Inside Flatpak:

- `Auto` and `PulseAudio` use `--socket=pulseaudio` (provided by
  pipewire-pulse on PipeWire desktops).
- The native PipeWire backend is disabled: Rust normalizes a saved
  `backend: "pipewire"` config to `auto`, `detect_backend` refuses an explicit
  PipeWire request in Flatpak, and the backend dropdown hides the PipeWire
  option.
- Display: `--share=ipc`, `--socket=wayland`, `--socket=fallback-x11`,
  `--device=dri`.
- Hotkeys: `--device=input` (Flatpak 1.15.6+/1.16+); host permissions still
  apply.
- Tray: `--talk-name=org.kde.StatusNotifierWatcher` for ksni.
- No `--share=network`.

### Extensions and build

GNOME Platform/SDK 51 is based on freedesktop SDK 26.08. With
`flatpak-builder` 1.4.12, install matching extensions (plain names work in the
manifest once the 26.08 branch is installed; otherwise flatpak-builder falsely
asks for branch 51):

```bash
flatpak install --user -y flathub \
  org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08 \
  org.freedesktop.Sdk.Extension.node24//26.08 \
  org.freedesktop.Sdk.Extension.llvm23//26.08
```

`llvm23` supplies `libclang.so` for `bindgen`; `LIBCLANG_PATH` points at
`/usr/lib/sdk/llvm23/lib`.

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

Flathub submission is not done. For submission, fork `flathub/flathub`, use
the `new-pr` branch, add the manifest + generated source JSONs + tests + public
screenshot, and open a PR. Native PipeWire inside Flatpak is not offered
because the only available permission is the broad whole-graph socket.

## AUR (Arch Linux)

Files in `packaging/aur/`: `PKGBUILD`, `.SRCINFO`, `LICENSE` (0BSD for the AUR
packaging files; upstream is MIT). Verified with `makepkg 7.1.0` on
Arch/CachyOS:

- `source` is the `v0.1.0` GitHub tag tarball; SHA-256
  `3025e78fd1ae2a33305c34a5c39f39405312960c5f8d6728faffa93bf1996f78`
- `depends`: `cairo`, `gdk-pixbuf2`, `glib2`, `glibc`, `gtk3`,
  `hicolor-icon-theme`, `libpipewire`, `libpulse`, `libsoup3`,
  `webkit2gtk-4.1` (`libpulse` supplies `pactl`; `desktop-file-utils` and
  `gcc-libs` were removed after `namcap` flagged them unneeded)
- `optdepends`: `pipewire`, `pipewire-pulse`, `pulseaudio`
- `makedepends`: `rust`, `nodejs`, `npm`
- `check()` runs `npm run check` and `cargo test --frozen` (**52 tests**)
- `package()` installs `/usr/bin/bubu`, desktop file, standard `256x256`
  icons, AppStream metadata and `/usr/share/licenses/bubu/LICENSE`

```bash
cd packaging/aur
makepkg --printsrcinfo > .SRCINFO
SRCDEST=/path/to/sources PKGDEST=/path/to/out makepkg -f --cleanbuild --noconfirm
namcap PKGBUILD
namcap bubu-*.pkg.tar.zst
```

Publishing to AUR requires an AUR account and SSH key (not done):

```bash
git -c init.defaultBranch=master clone ssh://aur@aur.archlinux.org/bubu.git
cp packaging/aur/PKGBUILD packaging/aur/.SRCINFO packaging/aur/LICENSE bubu/
cd bubu
git add PKGBUILD .SRCINFO LICENSE
git commit -m "Initial package release: bubu 0.1.0-1"
git push origin master
```

Regenerate `.SRCINFO` after metadata changes and update `pkgver`/checksum with
each tag (`updpkgsums PKGBUILD`).

## GitHub release flow

Current release: <https://github.com/FreeVisionz/bubu/releases/tag/v0.1.0>
contains the tested `.deb`, `.rpm`, AppImage, `.flatpak`, AUR `.pkg.tar.zst`
and `SHA256SUMS`.

For future releases, tag tested source, build on Ubuntu 24.04 with the
commands above, build/test Flatpak + AUR, then:

```bash
gh release create v0.2.0 \
  src-tauri/target/release/bundle/deb/*.deb \
  src-tauri/target/release/bundle/rpm/*.rpm \
  src-tauri/target/release/bundle/appimage/*.AppImage \
  io.github.freevisionz.bubu-x86_64.flatpak \
  bubu-0.2.0-1-x86_64.pkg.tar.zst \
  SHA256SUMS --title "bubu 0.2.0" --notes "…"
```

Update the Flatpak `tag`/`commit`, AUR checksum, README/doc test notes and
release notes each release.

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
