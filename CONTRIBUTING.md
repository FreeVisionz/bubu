# Contributing to bubu

Thanks for wanting to improve bubu. Keep changes focused and test what you touch.

## Before opening an issue or PR

- Search existing issues and PRs first.
- **Security issues:** report them privately via [SECURITY.md](SECURITY.md), never in a public issue.
- One logical change per PR. Update docs or packaging notes when behavior changes.

## Development setup

Requirements: Linux, Rust stable, Node 22+, and the native development packages listed in [docs/PACKAGING.md](docs/PACKAGING.md).

```bash
npm ci
npm run tauri dev
```

## Checks

Run these before opening a PR:

```bash
 npm run check
 npm run build
 cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
 cargo test --manifest-path src-tauri/Cargo.toml
 cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

For audio, routing, hotkey, packaging or UI changes, also test the affected backend (PipeWire/PulseAudio) and session (Wayland/X11) manually when possible.

## Project constraints

- **Offline by design.** No runtime network requests, telemetry, update checks, CDNs, web fonts or remote assets.
- **Keep resource usage bounded.** Prefer existing patterns over new dependencies; avoid unbounded buffers and busy loops.
- **Security boundaries matter.** Treat file imports, config parsing, debug export, evdev/X11 hotkeys, PipeWire/PulseAudio routing and the Tauri/webview surface as trust boundaries.
- **Packaging is tested, not assumed.** If you change packaging, update [docs/PACKAGING.md](docs/PACKAGING.md) only with commands/results you actually verified.
- Commit messages follow the existing Conventional Commits style (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`).

CI runs frontend checks plus Rust tests and clippy on every PR. Dependency updates are handled by Renovate (npm/Cargo) and Dependabot (GitHub Actions and security updates).
