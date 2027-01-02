# TODO — Listening history, likes & stats

Goal: reliable personal stats (stations and artists whose tracks I like most, and more). Each batch builds on the
previous one.

**Principles**
* The raw ICY title in `listening_history` is never altered: everything else is derived from it and can be recomputed.
* The station is identified by its ID (Radio-Browser UUID or `user:…`), never by its name.
* No manual correction of parsed titles (too complex for now). Stats rely on safe data instead: artist and album
  rankings only count tracks recognised by MusicBrainz, and show the number of unrecognised tracks next to them.

**Target model**
```
listening_history  (raw title + parsed artist / title)  ── track_id (via MusicBrainz) ──▶ tracks ──▶ artists, albums
likes              (history entry, station_id, liked_at)
listening_sessions (station_id, started_at, ended_at)
```

---

## Batch 2 — Liked tracks & title parsing
To do early: the station a track was liked on cannot be recovered later.

- [x] `likes` table: history entry, `station_id` at the time of the like, `liked_at`.
- [x] ♥ on each history row, and in the player next to the title on air.
- [x] "Liked" filter in the History tab.
- [x] Parse the raw title into `artist` + `title` columns, at logging time (Rust):
  - strip a trailing station signature (segment after ` - ` or ` | ` containing a domain, "on air", or a name close to
    the station's, e.g. `- Classic Vinyl on walmradio.com`);
  - `Artist - Title` (ICY convention) if a ` - ` remains, otherwise split on the **last** ` by ` (`Title by Artist`);
  - no separator: everything is the title, artist empty.
- [x] Re-parse existing rows at startup (safe: the raw title is kept).
- [x] Search query cleaned of noise (`(Remastered 2011)`, `[Live]`, `(Radio Edit)`, `/`, `:`, `!`); "Copy title"
  copies `Artist - Title`.
- [x] Display: title in bold, `Artist · Station · time` below.
- [x] Tests on ~20 real raw titles (walmradio format, `Artist - Title`, "Stand By Me by Ben E. King", station
  suffixes, titles without a separator).
- [x] Station favorite from a history row (stream URL resolved via Radio-Browser by UUID on click).
- [x] Text search in the history.

## Batch 3 — Listening sessions
Also to do early: without it, listening time and like rates cannot be computed for past days.

- [x] `listening_sessions` table: `station_id`, `started_at`, `ended_at` (start on play, end on stop, station change,
  error or app exit).
- [x] Close sessions left open by a crash at the next startup (at the last one-minute heartbeat).

## Batch 4 — MusicBrainz enrichment
Can come later without losing anything: it works from the raw titles already stored. Only **liked** tracks are
identified (all the stats need), and only once the setting is turned on in ⚙ (off by default: titles leave the device).

- [x] Look up `artist` + `title` on MusicBrainz (free, no key, 1 request/s, `User-Agent` required).
- [x] `tracks`, `artists`, `albums` tables keyed by MBID (recording, artist, release group — not a specific release,
  so compilations do not skew the stats).
- [x] Release date, tags (genres), artist country.
- [x] Resolution status per track: `parsed` / `matched`.
- [x] Background queue, offline-tolerant (retries when the network is back).

## Batch 5 — Stats screen
- [x] Stations: likes, and **like rate** (likes ÷ tracks heard, likes per listening hour) — raw counts favour the
  station listened to most.
- [x] Artists, albums: tracks liked (MusicBrainz-recognised tracks only, with the unrecognised count shown).
- [x] Discovery: stations that brought new artists (first like of an artist), new artists liked per month, tracks heard
  on several stations.
- [x] Listening profile: time per station, day of week and hour; decades and genres of liked tracks; artist countries.
- [x] Station quality: repetition (same track per week), diversity (distinct artists per 100 tracks), share of
  unrecognised titles (ads, jingles, missing metadata).

Caveat: a title in the history means it was **announced** while listening, not that it was heard in full. Real
listening stats must be crossed with the sessions.

---

## Ideas

**Worth doing**
- [ ] Scrobbling to ListenBrainz (user token pasted in ⚙, no OAuth), then Last.fm. A like becomes a "love". Only
  submit a track after ~half of it or 4 min on the same station (a title is announced, not necessarily heard; use
  the sessions). Off by default, with a text saying what leaves the device.
- [x] Volume normalisation across stations: Constant volume, a per-station EBU R128 loudness learned while listening
  and stored in the DB (`docs/11-loudness.md`).
- [x] Track notifications while in the background (setting in ⚙, off by default).
- [x] Share a station or a list with a friend: a link carrying it in its fragment, a static page on
  `getsoundfolk.github.io`, `soundfolk://` on desktop, paste into the search (`docs/16-sharing.md`).

**Smaller**
- [ ] Make the tray optional; check GNOME without the AppIndicator extension (closing may hide the window with no
  icon to bring it back).
- [ ] Setting to use the system title bar (window decorations).
- [x] Launch at login (`tauri-plugin-autostart`), hidden in the notification area, without playing.
- [ ] Audio quality Low / Auto / High: pick among a station's streams by bitrate (Radio-Browser often lists several).
- [ ] When a stream fails, fall back to another stream of the same station (a similar station: see
  `docs/10-discovery.md` §6.1).
- [ ] Drop `tauri-plugin-clipboard-manager` (~10–15 crates fewer, mostly `image`, for text only): a small `copy_text`
  command on `arboard` with `default-features = false, features = ["wayland-data-control"]`. Not
  `navigator.clipboard`: WebKitGTK only allows it right after a click in the page, so "Copy" from the native
  right-click menu (`main.ts`) and the recipe fixture copied after a page fetch (`commands.rs`) would be refused.
  Retest on X11 and Wayland. Low priority: build time and binary size only.
- [ ] **Next release**: drop `ring`, the second TLS crypto library next to `aws-lc-rs` (reqwest's). Remove `rustls-tls`
  from `tauri-plugin-updater`'s features in `Cargo.toml`: reqwest should already bring TLS through its own `rustls`
  feature. Today the updater makes `ring` the default of the whole process when it checks for updates and none is
  set, so the library in use can depend on whether a check has run. Test a real update (check, download, install)
  before shipping.
- [ ] Clock drift between the station's server and the sound card (desktop engine). Nothing compensates it: at a
  typical 20–100 ppm the connect burst (3–5 s) runs out after ~10–70 h of unbroken listening (a 1 s gap, then
  rebuffering), or the lag builds up until Icecast drops the client. Reconnects (sleep, network change) reset it.
  **Measure first**: log the buffer fill every minute, play two or three stations overnight (one at 44.1 kHz, one
  at 48 kHz). If it moves by more than ~0.5 s/h, or gaps show up with no network cause: replace `rubato::Fft` by
  rubato's high-quality sinc `Async` resampler, its ratio nudged by a few ppm from the buffer fill (not `Slip`,
  the cheap variant). Desktop only: on mobile `AVPlayer` / `ExoPlayer` keep the hardware decoding (battery).
- [ ] Suggest corrections to a station's catalog entry. Done and parked on branch `radio-database-corrections`
  (station sheet → "Suggest a correction": checks stream, website and logo, fills in what it finds, opens GitLab
  with radio-database's JSON file). Parked because the channel is barely processed (checked 2026-11-05): no merge
  request merged since May 2025 (227 open), 37 of 41 issues open, the maintainer commits from other sources; and a
  non-member needs a fork first (GitLab's new-file page answers 404 until then). Resume if the maintainer says
  which channel he reads (his FAQ also gives an e-mail). Lighter variant: keep the checks, then link to
  https://www.radio-browser.info/owners (stream owners' `icy-*` headers, applied within 24 h) and to a prefilled
  issue (`/-/issues/new?issue[title]=…&issue[description]=…` works without a fork).
- [ ] Sign the Windows and macOS packages, so that they install without warnings (today SmartScreen asks for
  "Run anyway", and Gatekeeper for "Open Anyway" in Privacy & Security; see [install.md](install.md)). macOS: an Apple
  Developer ID and notarization, which needs the Apple Developer Program ($99 a year; Apple waives it for some
  non-profits). Windows: a code-signing certificate, from SignPath Foundation (free for open source projects it
  accepts), Certum's open source certificate, or Azure Trusted Signing (about $10 a month, with eligibility
  rules). Check each offer's terms when picking one; signing goes in `release.yml`, keys in protected secrets.
- [ ] When GitHub announces the end of the `ubuntu-22.04` runner image: build the `.deb` and the AppImage in a
  `container: ubuntu:22.04` on a newer runner (`release.yml`, job `linux`; `ci.yml`, job `rust`), so that they
  keep glibc 2.35 and still install on Ubuntu 22.04 and Debian 12 (LTS until 2028). In the container: no `sudo`,
  and the AppImage tools may need FUSE (`--appimage-extract-and-run`). Move the base to 24.04 only once Debian 12
  is out of LTS.

**From desktop radio player feedback (r/selfhosted, r/linux…)** — not yet in the app:
- [x] Tray menu: play / pause, mute, switch between favorite stations.
- [x] Reconnect after suspend or a network change, however long it lasted (network watcher, see
  `docs/04-audio-engine.md`). Still to check on a real suspend / Wi-Fi → 4G switch.
- [x] Logarithmic volume curve: the gain is the cube of the slider position (`audio::gain`).
- [x] Keyboard shortcuts: Space play / pause, M mute, Ctrl+F / Ctrl+K search, arrows to move between stations
  (main window only; the mini player has none yet).
- [x] Album art for the track on air, in the player: from the station, Deezer, iTunes or the Cover Art Archive, in
  the order set in ⚙; station logo otherwise (`covers.rs`). The media controls (MPRIS) show the station's logo.
- [x] Export the history (CSV / JSON).
- Search filters by codec and bitrate: not done on purpose. Technical details belong to the station sheet
  (`docs/06-ui-principles.md` §5); quality shows as an *HD* badge instead (`docs/09-search-filters.md` §3.2).
- [x] Follow the system light / dark theme: Settings › Appearance, System / Light / Dark (`src/lib/theme.ts`).
- [x] Mini player (`mini.rs`, `MiniPlayer.svelte`): an always-on-top window that stands in for the main one
  (which closes: one web view at a time). Full (560 × 180: cover, track, volume, ♥, favorites or recent titles,
  previous / play / next favorite) or compact (320 × 88); size and position kept. From the player's header or the
  tray menu; back from its own button, the tray or a window manager close.
- [ ] Sleep timer in the player: stop after 15 / 30 / 60 min, the volume fading out over the last minute.
- [ ] Import favorites and personal stations (M3U, JSON); the M3U export exists (Listen → Export M3U). Personal
  stations kept as they are, Radio-Browser stations matched by UUID, else by stream.
- [x] Measure memory use and keep a target (< 50 MB while playing, window closed) — the main argument against
  Electron players. `.github/scripts/measure-memory.sh`, figures in `docs/02-architecture.md` §6: 41 MB launched at
  login, ~157 MB window open (the web views drawn without the GPU on Linux: −22 MB, `SOUNDFOLK_GPU_RENDERING=1` undoes it).
- [ ] Meet the target after the window has been opened once: 68 MB once closed again, since WebKit's network process
  is stopped (`memory.rs`). The app process keeps ~26 MB from the web view: Mesa, WebKit code pages, heap in use.
- [ ] Memory target checked by the CI: the app launched with `--hidden` under Xvfb, playing a stream served locally,
  fails above 50 MB. Alone on the machine it reads ~46 MB, not 41 (`docs/02-architecture.md` §6): little margin.
- [x] Reload the page when WebKit's web process crashes, instead of leaving a blank window (the music plays on: it is
  in the app process): `web_crash.rs` on Linux, at most three times a minute; Tauri does it on macOS.
- [ ] The same on Windows: WebView2's `ProcessFailed` event, through `webview2-com` (a new direct dependency).
- [ ] Measure memory on Windows and macOS, window closed, open, then closed again: only Linux has been measured.
- [x] A core crate without Tauri (`soundfolk-core`, next to `crates/nowplaying`): tested without a web view, shared
  with the Blitz app, and reusable by the mobile apps. Still one process: a separate one for the interface was
  weighed and set aside (high cost, memory gain mostly on Linux).
- [x] An experimental app on that core without a web view, drawn by Blitz (`src-blitz`, Linux, not published): player,
  favorites, search, history, themes, icon and media keys. 45 MB window open, 41 closed again
  (`docs/02-architecture.md` §6).
- [ ] Decide what the Blitz app becomes. Before it could be published: a screen reader that can use it, and
  stable releases of Dioxus Native and Blitz. Missing next to the Tauri app:
  choosing the logo of a station, links dropped on the window, registering `soundfolk://`, ICO and BMP logos, updates,
  and a try on Windows and macOS.

**UI pattern to reuse**: ordered sources (drag to reorder, a switch each, a type badge, "a disabled source is never
queried") — for "Find this track on" or recipe sources. If lyrics come one day, LRCLIB plain text is enough (no
playback position on radio, so no reliable sync).
