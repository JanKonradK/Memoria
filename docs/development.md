# Developer guide

For download and daily-use instructions, see the [README](../README.md) and the [guide](guide.md).

## Run from source

CI and releases use Node **26.13.1** (any Node 24.15+ or 26+ works) and stable Rust for `desktop/tauri`.

```sh
npm install
npm run dev          # web app at http://localhost:5183
npm run desktop      # Rust/Tauri Windows host
npm run check        # lint, format, typecheck, unit + Rust tests, builds
```

## Code layout

| Location                      | Responsibility                                                          |
| ----------------------------- | ----------------------------------------------------------------------- |
| `shared/src/`                 | Types, Zod validation, migrations, HLC merge, energy, and reset math    |
| `app/src/store.ts`            | Local state mutations and IndexedDB persistence                         |
| `app/src/selectors.ts`        | Derived dashboard data                                                  |
| `app/src/components/`         | React UI and shared controls                                            |
| `app/src/data/seed-feed.ts`   | Event facts and source notes                                            |
| `app/src/data/seed-events.ts` | Seed import rules (preserves owner edits and deleted events)            |
| `desktop/tauri/`              | Rust Windows host (WebView2, loopback API, LAN sync, connectors, OCR)   |
| `android/`                    | Capacitor Android project (`LanDiscoveryPlugin`, Keystore, Play/direct) |
| `crates/` & `apps/`           | Rust/Dioxus desktop port workspace                                      |
| `relay/`                      | Optional Cloudflare Durable Object mailbox relay for remote mobile sync |
| `scripts/` & `app/scripts/`   | Packaging, signing, Android build, icon/logo generation, and feed tools |

Read [AGENTS.md](../AGENTS.md) before making changes.

## Event feed & presets

- Edit [app/src/data/feed/current.json](../app/src/data/feed/current.json) and [app/src/data/seed-feed.ts](../app/src/data/seed-feed.ts) for event dates. See [feed-notes.md](feed-notes.md) for date rules.
- Run `npm run feed:archive` to archive ended events, or `npm run export:events` to regenerate `app/public/feed.json`.
- Edit [shared/src/presets.ts](../shared/src/presets.ts) for game defaults; keep preset task keys stable.

## Storage & sync

- Browser/WebView uses IndexedDB; Windows also stores `%APPDATA%\memoria\state.json`.
- Loopback API (`/api/state`, `/api/sync`, `/api/events`) binds to `127.0.0.1` on port `17817` (fallback `17818`/`17819`) with a per-run bearer token.
- Phone Wi-Fi sync uses port `17820` (TCP for X25519 + XChaCha20-Poly1305 encrypted sync, UDP for LAN discovery).

## Packaging & releases

```sh
npm run build
npm run package        # builds dist/release/Memoria-win-x64.zip + Memoria-setup-x64.exe (requires NSIS)
npm run build:android  # builds signed APK (requires JDK 21 + Android SDK; see android-signing.md)
```

To cut a release:

1. Bump the version in `package.json`, `app/package.json`, `shared/package.json`, `desktop/tauri/Cargo.toml`, `desktop/tauri/tauri.conf.json`, and `crates/Cargo.toml`.
2. Write release notes in `docs/releases/<version>.md`.
3. Run `npm run check`, commit, tag `<version>`, and push the branch and tag. GitHub Actions ([release.yml](../.github/workflows/release.yml)) builds, signs, and publishes the Windows installer, portable ZIP, Android APK, and `SHA256SUMS.txt`.
