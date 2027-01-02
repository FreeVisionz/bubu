# Security Policy

## Reporting a vulnerability

If you discover a security vulnerability in bubu, please report responsibly.

Do NOT open a public issue for security vulnerabilities.

Instead, use [GitHub's private vulnerability reporting](https://github.com/FreeVisionz/bubu/security/advisories/new) to submit a report through the repository.

Include:
- Affected version/commit
- Description of the vulnerability
- Potential impact
- Suggested fix (if there is)

## Scope

In Scope:
- Audio backend (PipeWire/PulseAudio) handling and `pactl` invocation.
- Global hotkey evdev/X11 listener.
- File/folder import, library handling, symlink and path checks.
- Config read/write and debug report export.
- Tauri/webview hardening (CSP, DevTools, context menu, shortcuts).
- Packaging (deb/rpm/AppImage/Flatpak/AUR).

Out of scope:
- Issues requiring root or a privileged helper.
- Attacks that need physical access or an already-compromised session.
- Denial of service from intentionally malformed files beyond the documented caps.
- Third-party desktop/audio stack vulnerabilities.

## Expectations
- bubu is offline: no network access, no telemetry, no update checks.
- No root helper, no systemd service, no device writes.
- Hotkey listener opens `/dev/input/event*` read-only, never grabs devices.
- Filesystem operations reject symlinks, enforce size/time caps, and write atomically.

## Dependency scanning

CI scans dependencies with OSV-Scanner on pull requests, pushes to `main`, and a weekly schedule (plus CodeQL). Time-limited exceptions for advisories with no fixed upstream release live in `src-tauri/osv-scanner.toml` and expire so they are re-reviewed.

