# Contributing

Thanks for helping! The easiest and most valuable contribution is **adding packages to the YAAT Ads DB**.

## YAAT Ads DB (`data/ads-db.json`)

Every package listed here is **always flagged and pre-selected** by *Remove ads* (no scoring, no heuristics). The user still sees the list and must confirm before anything is removed.

Format (same shape as the personal `hai-ads.json`):

```json
{
  "name": "YAAT Ads DB",
  "version": 1,
  "packages": {
    "com.example.fakecleaner": {
      "label": "Super Cleaner Pro",
      "note": "Fake cleaner, shows full-screen ads in the background",
      "reasons": ["Full-screen ads while the phone is locked"]
    }
  }
}
```

Keep `packages` sorted alphabetically. `label`, `note` (max 200 chars) and `reasons` (max 3) are optional but evidence helps.

### Rules

- Only clear ad / adware / fake cleaner or booster / scareware apps.
- Never system-critical or legitimate apps (`android.*`, `com.android.*`, Google Play services, launchers...). These are rejected by tests.
- Explain in the PR where you saw it (device, ROM, Play Store link, screenshots).
- `cargo test -p toolkit-core` validates the file (valid names, no duplicates, no protected packages). CI must be green.

Tip: in the app, *Remove ads → "Copy DB for a PR"* copies the packages in your personal DB in the right format.

## Code

Rust core in `crates/toolkit-core`, thin Tauri commands in `src-tauri`, Svelte UI in `ui/`. Run `cargo test --workspace` and `npm --prefix ui run check` before opening a PR. YAAT is read-only toward firmware: no flashing.

## Versioning

Small fix -> `node scripts/bump.mjs patch` (1.0.0 -> 1.0.1). New feature -> `node scripts/bump.mjs minor` (1.0.1 -> 1.1.0). Then commit, `git tag vX.Y.Z` and push the tag: CI builds the installer and the in-app updater picks it up.

---

**Tiếng Việt:** thêm package quảng cáo vào `data/ads-db.json` (xem định dạng ở trên), mô tả bằng chứng trong PR. Package trong DB này luôn được đánh dấu và chọn sẵn khi quét, nhưng người dùng vẫn phải xác nhận trước khi xoá.
