# Game news review — 2026-12-06

Researched across all 10 games by three parallel Claude Opus 5.5 research subagents and independently audited by a fourth Claude Opus 5.5 verifier subagent against `docs/feed-notes.md` and `shared/src/event-feed.ts`.

## Active reward codes verified (2026-12-06)

| Game           | Code               | Rewards                                                  | Expires                                              |
| -------------- | ------------------ | -------------------------------------------------------- | ---------------------------------------------------- |
| Genshin Impact | `THEWORLDSHELOVES` | 100 Primogems + 10 Mystic Enhancement Ore                | `2026-12-07T00:00:00-04:00` (`2026-12-07 04:00 UTC`) |
| Genshin Impact | `CRYOARCHONAFS`    | 100 Primogems + 5 Hero's Wit                             | `2026-12-07T00:00:00-04:00` (`2026-12-07 04:00 UTC`) |
| Genshin Impact | `THEHEADMAID`      | 100 Primogems + 50,000 Mora                              | `2026-12-07T00:00:00-04:00` (`2026-12-07 04:00 UTC`) |
| Umamusume      | `Grandmasters1201` | GameTora-verified 2nd Anniversary / Grand Masters reward | `2026-12-07T01:00:00Z`                               |

## Per-game verification summary & sources

- **Genshin Impact (`genshin`):** Confirmed v7.2 Phase 2 banners (Zibai / Linnea reruns, 4★ Illuga / Aino / Ningguang, 11-24 18:00 – 12-15 14:59 server), Frames of Fierce Splendor, Ley Line Overflow, TCG Heated Battle (`genshin:20663`), Starlight Voyage (`genshin:21992`), v7.3 Special Program (`2026-12-04 20:00 UTC+8`), and v7.3 maintenance (`2026-12-16`, estimated hours `notify: false`). Sources: official HoYo announcement API (`sg-hk4e-api.hoyoverse.com`), Gematsu, Final Weapon, Icy Veins, Game8, HoyoBuild, Insider Gaming, Player.One.
- **Honkai: Star Rail (`hsr`):** Confirmed v4.7 Phase 2 character/Light Cone reruns and trials (`hsr:1406`, 12-02 12:00 – 12-22 15:00 server), Planar Fissure (`hsr:1453`, passive), 4.7 bug compensation (`300 Stellar Jade`, claim by 12-11 23:59 UTC+8), and predicted v4.8 broadcast window. Sources: official HoYo announcement API (`sg-hkrpg-api.hoyoverse.com`), Timesaver, HSR Tierlist.
- **Zenless Zone Zero (`zzz`):** Added full v3.4 slate from official notices (Sunbringer & Robin banners + W-Engines to `2027-01-12 14:59` server, flagship "Lost in a Theatrical Dream", trials, login & combat events), adjusted Deadly Assault transition around 12-02 maintenance, added Shiyu Defense cadence, v3.5 predicted livestream and maintenance, and dropped the aired 3.4 livestream row per verifier check. Sources: official HoYo notices, GachaFans, Dot Esports.
- **Wuthering Waves (`wuwa`):** Confirmed v3.8 Phase 2 (`12-03 10:00` – `12-21`, unconfirmed close hour kept `notify: false`), Chord Cleansing (`12-14` – `12-21`), official v4.0 Special Broadcast (`12-11 19:00 UTC+8`), and v4.0 launch (`12-22`). Sources: InvenGlobal, GuruGamer, Buffget.
- **Arknights: Endfield (`endfield`):** Confirmed v1.7 maintenance (`11-24 17:00–23:00 UTC-5`, compensation kept on separate `seed:endfield:1.7-compensation` row per verifier fix) and full v1.7 slate (21 rows) through `2027-01-06 17:00 UTC-5`. Sources: official Gryphline notice 0740 (`endfield.gryphline.com/en-us/news/0740`), endfield.wiki.gg, endfieldtools.dev, GamsGo.
- **Neverness to Everness (`nte`):** Added 8 official Dec 2 update rows (maintenance + 300 Annulith, Exe "Offline Equations", Dotted Horizon Arc, Chaos "Forsaken Path" rerun, What's Desired rerun, Tycoon's Deck, Fons Rush, Magic Lucky Flip). Sources: official Perfect World notice (`nte.perfectworld.com/en/article/news/gamenews/20261201/265321.html`), MassivelyOP, ntebuild.
- **Goddess of Victory: NIKKE (`nikke`):** Confirmed Dec 3 maintenance (`11:00–18:00 UTC+9`), winter update events & banners (Bready to 12-24, Quiry 12-10 – 12-31, Diesel rerun, Costume Gacha close, Overclock S10→S11 transition). Sources: kakao.gg, Maxcrit, Animon, InvenGlobal.
- **Love and Deepspace (`lads`):** Confirmed Immortal's Lullaby (Dec 3–17) and Dec 3 maintenance (`UTC+8`); derived Hunter Contest S24 kept `notify: false`. Sources: official X posts, Animon, bannerhistory.app, loveanddeepspace.wiki.gg, Popbela.
- **Umamusume: Pretty Derby (`uma`):** Fixed 2nd Anniversary Part 1 end (`12-01 21:59 UTC`) and reward (`1500` Carats, split with Part 1 missions), added December schedule & Champions Meeting Pisces Cup (CM23, inferred 21:59 close and community-only dates kept `notify: false` per verifier fixes), and added active code `Grandmasters1201`. Sources: official December schedule, GameTora, UmaMoe, gachafeed.
- **CookieRun: Crumble (`crumble`):** Fixed Crumb Clash Pre-Season close (`12-07 13:00 UTC+9`), Rift S5 close, Moonlight gacha & pet pick-up confirmed close (`12-17 13:00 UTC+9`), and kept unconfirmed/snippet-based v1.8 entries `notify: false`. Sources: cookierun.wiki, EOG.GG, InvenGlobal.

## Verifier fixes applied

1. Removed aired `seed:zzz:3.4-livestream` so only the 5 upcoming/current patch livestreams remain.
2. Removed duplicate `reward: 1800` from `seed:endfield:1.7-maint` (already tracked on `seed:endfield:1.7-compensation`).
3. Set `notify: false` on `seed:uma:cm-pisces-2026-12`, `seed:uma:2026-12-27-scout:supports`, `seed:uma:2nd-anniv-missions`, `seed:uma:2nd-anniv-part-2-login`, and `seed:crumble:1.8-cinnamon-pickup`.
4. Trimmed pre-December ended rows (`end < 2026-12-01`) and moved source URL citations into this review document so `app/src/data/feed/current.json` stays within the 95 KB raw bundle budget.
