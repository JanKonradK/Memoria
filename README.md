# Memoria

**A local-first app and sync engine that keeps one dataset consistent across a Windows PC, an Android phone and the browser: offline by default, no account, and an optional relay that only ever sees ciphertext.**

Memoria is a personal planner for recurring schedules, limits and deadlines, each running in its own time zone. The engineering is in the parts users never see: deterministic merging of offline edits, encrypted device-to-device sync, and schedule calculations across IANA time zones. About 50 people have tried it on Windows and Android; the interface was reworked after their early feedback.

**[Download the latest release](https://github.com/JanKonradK/Memoria/releases/latest)** · [Developer guide](docs/development.md) · [Security model](docs/publisher-trust.md)

## Architecture

```
 app/  React + Vite UI         desktop/tauri  Rust host (WebView2)      android/  Capacitor
            \                          |  loopback API, per-run token           /
             '------------ shared/  TypeScript domain core -------------------'
                  types · Zod validation · schema migrations · HLC merge · time zones
 Storage  IndexedDB (browser/WebView) · local state file (Windows) · JSON backups
 Sync     Wi-Fi :17820  X25519 → HKDF-SHA256 → XChaCha20-Poly1305
          · Tailscale (100.64.0.0/10) · optional Cloudflare Durable Object relay (relay/)
```

## Design decisions

- **One merge implementation.** The Rust host runs the same bundled TypeScript core in QuickJS (`desktop/tauri/src/core.rs`), so there is no second copy of the merge rules to drift.
- **Hybrid logical clocks per row** (`shared/src/hlc.ts`). `(wall, counter, device)` gives a total order with deterministic tie-breaks, so concurrent offline edits on two devices converge the same way everywhere, even with a skewed clock.
- **Deletes are tombstones**, kept for 365 days and slimmed to the required fields after 90 (`shared/src/merge.ts`), so a device that comes back late cannot resurrect deleted rows.
- **One serialized state writer** is shared by the loopback and Wi-Fi listeners.
- **Safe first sync.** The phone reads before it writes. If each side holds data the other has never seen, the user decides before anything is merged.
- **Versioned schema.** Every payload is validated with Zod and upgraded through explicit migrations (`shared/src/migrations.ts`).
- **Time zones.** Every schedule carries its own IANA zone (Luxon), and resets are computed in that zone.

## Security

- QR pairing uses a temporary code. Validation rejects unrelated codes and non-local addresses, and the app never scans the network.
- App-level authenticated encryption (X25519 key agreement, HKDF-SHA256, XChaCha20-Poly1305; `shared/src/lan-crypto.ts`, `desktop/tauri/src/lan.rs`) replaces self-signed certificate pinning. Request and reply keys are derived separately and bound to both device identities.
- Local API: a new token is minted each run and sent in a header, never stored on disk.
- Updates: Ed25519-signed manifests are verified before install. Android also checks the APK signature.
- Stored credentials are sealed with Windows DPAPI or the Android Keystore, and excluded from backups and sync.

## Quality

- 186 test and spec files: Vitest unit tests for the shared core, the app and the desktop bundle; Playwright end-to-end tests for responsive layouts, keyboard control and accessibility (axe-core); Rust tests via `cargo test`.
- `npm run check` runs lint, formatting, type checks, all unit and Rust tests, builds and PWA checks in one command.

## Install

- **Windows:** `Memoria-setup-x64.exe` from the [latest release](https://github.com/JanKonradK/Memoria/releases/latest). No administrator prompt, and it updates itself. If SmartScreen warns, choose **More info → Run anyway** (the installer is not code-signed yet).
- **Android 7+:** `Memoria-android.apk` from the latest release. Updates install over the existing app.

The [user guide](docs/guide.md) covers syncing a phone, reminders and backups.

## Development

```sh
npm install && npm run dev       # web app
npm run check                    # lint, types, unit + Rust tests, builds
npm run test:e2e                 # Playwright
npm run desktop                  # Rust/Tauri Windows host
npm run build:android            # signed APK (JDK 21, Android SDK)
```

Built with AI coding assistants (Claude Code, Codex); architecture, testing and release decisions are mine.
