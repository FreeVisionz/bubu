## Summary

<!-- What changed and why? Link related issues. -->

## Testing

 - [ ] `npm run check`
 - [ ] `npm run build`
 - [ ] `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`
 - [ ] `cargo test --manifest-path src-tauri/Cargo.toml`
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
- [ ] Manual audio/UI check if relevant (mention backend and Wayland/X11)

## Notes

- [ ] No runtime network calls, telemetry, external fonts/CDNs, or new dependencies without need
- [ ] Packaging or docs updated if user-visible behavior changed
