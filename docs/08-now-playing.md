# 🎶 Now playing

How Soundfolk finds the track on air, including for streams that do not announce it.

## 1. Where the title comes from
For each playback, the first source that gives a title wins:

1. **The stream itself**: ICY `StreamTitle`, or Vorbis comments in Ogg / Opus / FLAC streams (Icecast starts a new
   Ogg chain at each title change; the decoder reads its tags and carries on without reconnecting). As soon as the
   stream announces a title, the web sources below stop.
2. **A local recipe**: one the user wrote, in `<config dir>/recipes/*.toml` (`~/.config/soundfolk/recipes`
   on Linux). See *Writing a recipe in the app* below.
3. **A shared recipe**: the list compiled from [`getsoundfolk/soundfolk-recipes`](https://github.com/getsoundfolk/soundfolk-recipes)
   (ODbL), downloaded once a day. See *The shared list* below.
4. **A bundled recipe**: `src-tauri/recipes/stations/*.toml`, embedded in the app at build time (a snapshot used
   offline before the first download).
5. **The streaming server's status page**, when the stream carries no metadata, or has announced nothing 20 s after
   opening: Icecast `/status-json.xsl`, Shoutcast `/stats?sid=1&json=1` or `/7.html`, AzuraCast
   `/api/nowplaying/{station}`. AzuraCast is tried first for streams under `/listen/{station}/…`, and for
   `/radio/{port}/…` through `/api/nowplaying` matched on the stations' mount points; it gives artist and title apart,
   start, length, cover, the next track, and the live DJ as the show. The adapter is used only if the document has
   the expected shape; the result is cached per server for the session.

HTML references that some stations leave in their titles (`Chevauche&#769;e`, `&amp;`) are decoded once, whatever the
source (`soundfolk_nowplaying::decode_references`; on HTML pages, the parser does it). Invisible characters (a byte order mark
before each title, zero-width spaces) are dropped from every source too; joiners stay, for emoji and some scripts.

`NowPlaying.source` says which one (`icy`, `stream_tags`, `recipe`, `server`). Recipes and status pages are read only
while the station plays. They can be turned off in ⚙ › Privacy ("Find the track on air on the station's website"):
the station's site sees the listener's IP address.

**AzuraCast details on ICY titles.** Almost every AzuraCast stream sends ICY titles, so its API is still read for
streams under `/listen/{station}/…` or `/radio/{port}/…`: once per ICY title (once more 10 s later if the API does
not know it yet), never closer than the minimum interval. The ICY title stays the one shown and stored as
`track_title`, and keeps its timing (the API runs 5–30 s ahead of the listener). When it matches the API's track on
air or one of the last five played (`song.text`, or `artist - title`, case and spacing ignored; some stations put a
track number in `text` and not in the ICY title), `NowPlaying.track` gets artist and title apart, length and cover,
and `next` the next track (on air only). The history row already logged takes the artist and title
(`title_source = 'source'`), and a like given meanwhile follows the new track key. An API that does not describe the
stream is not read again for it in the session.

**Checking it is AzuraCast and this stream.** The URL only says which adapter to try first. The document must have
AzuraCast's shape (`station.shortcode`, `station.listen_url`, `station.mounts`, `now_playing.song.text`), and list
the stream: one of the station's URLs has the same path (main, mount points, remote relays, HLS; any host), or,
behind the proxy, the station named by `/listen/{station}/` has that mount point, or a mount point on the port of
`/radio/{port}/` does. `/api/nowplaying` lists every station of the server: one that lists none of them is
rejected, even alone. During a live show the next track is not announced (it is what the AutoDJ plays after it).

When the source gives the artist and title apart (recipes, Vorbis comments), `NowPlaying.track` carries them, the
history stores them as given (`listening_history.title_source = 'source'`, never re-parsed) with the real start time,
and the system media controls show them as is. `NowPlaying.next` is the announced next track ("Up next" in the
player).

## 2. Recipes
One TOML file per station, data only (no scripting, one URL). The JSON Schema is
[`src-tauri/recipes/recipe.schema.json`](../src-tauri/recipes/recipe.schema.json) (Taplo uses it through the
`#:schema` line).

```toml
#:schema ../recipe.schema.json
schema = 1
name = "Fréquence 7"
match = { streams = ["live.aurafm.org/Frequence7"] }   # and/or stations = ["<Radio-Browser UUID>"]
fetch = { url = "https://www.frequence7.net/player/" } # every = "30s": only a fallback hint
ignore = ["^Jingle"]                                   # titles that are not tracks (see below)

[extract]
type = "html"                 # html (CSS selectors), json (dotted paths) or text (one regex)
item = "li.event_0"           # the element holding the track on air
artist = ".artist"
title = ".title"              # or text = "…" for "Artist - Title" in one value
start = ".played-at"          # Unix time, ISO 8601, or the station's local HH:MM:SS
duration = "@data-duration"   # `@attr` = attribute of the item; `sel@attr` = of a child
next = "li.event_1, li.event_2, li.event_3"

[[test]]                      # replayed by the tests and `recipe-check test`
page = "../fixtures/frequence7.html"
at = "2026-11-04T21:39:08Z"
artist = "BLACK RAINBOWS"
title = "Children Of Fire And Sacrifices"
started_at = "2026-11-04T21:36:51Z"
next_title = "Nino"
```

* `match.streams` are written without the scheme, compared case-insensitively; a trailing `*` matches a prefix.
* Fixtures keep only the useful fragment of the page (third-party content, excluded from the recipes licence).
* A recipe declaring a newer `schema` than the app reads is skipped, not an error.
* A `text` pattern can read a JSON page, for what dotted paths cannot say (the element marked `onair`): the JSON
  escapes in its groups (`\u00ed`, `\"`) are decoded. Older apps show them as written.
* `separator` (html and json) splits a `text` that is not written with a dash: `text = "line"`, `separator = " • "`
  for `"Artist • Title"`. It splits at the first one, in the `next` tracks too. A text without it is not a track (a
  show, a slogan).
* `end` (html and json) is when the track ends, in the same formats as `start`, for a page that gives no duration:
  `end = "endTime"`. It matters when the page does not announce the next track. An end that makes no sense (before the
  start, 12 hours later) is left out.
* `separator` and `end` need `schema = 2`, recipes without a page, `order` and tests on titles `schema = 3`; other recipes
  stay at `schema = 1`, which older apps read.
* A recipe's **id** is its file name without `.toml`. Layers, highest first: local, shared, bundled. A recipe
  replaces the ones with the same id below it, whatever their `match` says; otherwise the first layer whose recipe
  matches wins. A local file that does not load is reported, and the recipe below it stays in use.

### Titles that are not tracks
`ignore` lists regular expressions matched against the whole title (`Artist - Title`): jingles, ads, shows. A title
that matches one is never logged in the history nor notified, **wherever it comes from**, the stream included, and
even with web titles turned off (nothing is fetched for it). What the player shows depends on the source:

* **on a page**, the title is skipped and the previous one stays;
* **in the stream** (or on the server's status page), it is shown: it is what the listener hears now, and keeping the
  last track during an hour-long show would be wrong.

When the stream announces its titles, there is no page to read: the recipe has neither `fetch` nor `extract`, and
needs `ignore` or `order` (below). Such a recipe is not a source of titles, so the server's status page is still tried if the stream
says nothing.

```toml
#:schema ../recipe.schema.json
schema = 3
name = "Radio BLV"
match = { stations = ["429e18ff-2486-400b-9e0d-0b7932a38cc0"], streams = ["live.aurafm.org/RadioBLV"] }
ignore = ['^Jingle Radio BLV$', '(?i)^\[([éÉe]mission|spot)\]']

[[test]]                      # on titles instead of a `page`
ignored = ["Jingle Radio BLV", "[Emission] Chez Tonton"]
kept = ["Kalandra - Till The End"]
```

Keep the patterns narrow: `^Jingle` alone would also drop a "Jingle Bells" announced without its artist. `kept` is
there to catch that. `(?i)` ignores case for unaccented letters only: write `[éÉ]`. *Share this recipe* does not handle these recipes (there is no excerpt to send): propose the
file on the repository.

### Titles written `Title - Artist`
Some stations announce every title the other way round (`Californication - Red Hot Chili Peppers`). Nothing in the
text tells, so the recipe says it:

```toml
schema = 3
name = "RDB - Radio des Boutières"
match = { streams = ["vps.cbad.fr/rdb.mp3"] }
order = "title-artist"
```

* It applies to the ICY titles of the stream, with nothing fetched, even with web titles turned off. A recipe that
  reads a page cannot have it: the page already says which is which.
* The artist is what follows the **last** dash, and no station signature is looked for there (`will.i.am` reads like
  a domain name). A title without a dash, or that `ignore` matches, is not split.
* The title stays as announced (`NowPlaying.title`, `track_title`, what `ignore` is matched against), as with the
  AzuraCast details: `NowPlaying.track` carries the parts. Tracks already in the history are not changed.
* Only for a station that **always** does it: check several titles first.

### The shared list
New recipes and fixes go to [`getsoundfolk/soundfolk-recipes`](https://github.com/getsoundfolk/soundfolk-recipes)
(its `README.md` is the contributor guide, `ARCHITECTURE.md` the design). Its CI replays the fixtures with
`recipe-check` built from this repository's `main`, then compiles every recipe, without tests, into
`https://getsoundfolk.github.io/soundfolk-recipes/v1/recipes.json` (`{"schema": 1, "recipes": [{"id": …, …}]}`;
`v1` is the list format, each recipe keeps its own `schema`).

`src-tauri/crates/core/src/recipe_list.rs`: the cached list (`<cache dir>/recipes/recipes.json`) is used at startup; it is
downloaded again when older than 24 h, with `If-None-Match`, only while web titles are on (GitHub sees the IP
address). A list that does not parse is ignored; entries this version cannot read are skipped one by one. The
station playing moves to its new recipe without interrupting the sound. `SOUNDFOLK_RECIPES_URL` overrides the
address (a fork, a local server). *Edit locally* on a shared recipe writes it as TOML (the list has no comments).

`src-tauri/recipes/stations` stays a copy of a few recipes of the shared list, refreshed by hand before a release.

### Writing a recipe in the app
Everything starts from the station, not from a list of recipes (no visible maintenance, see `06-ui-principles.md`):

* **ⓘ in the player** opens the station sheet. *Track on air* says where the title comes from (the stream, a recipe
  and which one, the server's status page, nothing), the last reading error, and a local file that does not load.
* **Edit locally** copies the recipe in use into the local folder (schema line pointing next to it, fixtures dropped)
  and opens it in the system editor. Without a recipe, **Create a recipe** writes a template with `match` already
  filled in (Radio-Browser UUID and stream) and the station's website as `fetch.url`, and explains the rest. The
  folder also gets `recipe.schema.json` for completion in editors that read `#:schema` (Taplo).
* **Save, then come back to Soundfolk.** The folder is never polled: recipes are parsed once, kept in memory and
  reloaded (only the files whose date or size changed) when the window gets the focus back, when a station starts and
  before a test. The station playing switches to the new recipe without interrupting the sound (the minimum interval
  between requests still holds). A notice then says what the recipe reads, or why the file is not used, or that it
  does not apply to the station playing.
* **Test** reloads the recipes, reads the page now and shows what was extracted: track, start, next track, show, the page's UTC offset,
  or the step that failed.
* **Share this recipe** (local recipes) reads the page now, keeps the excerpt the recipe reads as a fixture
  (`soundfolk_nowplaying::fixture`: the track on air, the next one and the show, with their ancestors, checked to
  read exactly like the whole page; `recipe-check test` refuses fixtures much larger than that), writes the `[[test]]` at the page's HTTP `Date`, and opens the *Share a recipe* issue form of
  `soundfolk-recipes` filled in; a bot there turns it into a pull request. A fixture too long for the link goes to
  the clipboard. Both files are also written to `<recipes folder>/to-share/`, laid out as in the repository.
* **Ask for a recipe** (no source found) opens the repository's *Request a station* form, filled in with the
  station's name, Radio-Browser page, stream and website.
* ⚙ › Privacy › **My recipes** counts the local files, lists those not used and opens the folder.

### `recipe-check`
```bash
cargo run -p soundfolk-nowplaying --bin recipe-check -- test recipes/stations/*.toml
cargo run -p soundfolk-nowplaying --features cli --bin recipe-check -- run recipes/stations/frequence7.toml
cargo run -p soundfolk-nowplaying --features cli --bin recipe-check -- fixture recipes/stations/frequence7.toml
cargo run -p soundfolk-nowplaying --bin recipe-check -- compile recipes/stations -o recipes.json  # ids = file names
cargo run -p soundfolk-nowplaying --bin recipe-check -- schema > recipes/recipe.schema.json
```
(from `src-tauri/`). `run` and `fixture` without `--page` fetch the live page (needs `--features cli`); `fixture`
writes `../fixtures/<id>.<ext>` and replaces the recipe's `[[test]]`.

## 3. Engine (`src-tauri/crates/nowplaying`)
A crate with **no I/O**, so a server daemon or WebAssembly can reuse it: the host fetches pages and passes them in.

* `recipe`: format, validation, matching. `extract`: HTML / JSON / text. `adapters`: Icecast, Shoutcast, AzuraCast.
  `fixture`: the excerpt of a page a recipe reads, and its `[[test]]`. `check`: tests, the published list.
* `clock`: local `HH:MM:SS` → instants without knowing the time zone. Real UTC offsets are multiples of 15 min; the
  current track started at most its length before the page's HTTP `Date`, which leaves one offset when the length is
  under 15 min (example: `Date` 21:39:08 UTC, track 22:36:51 → 22:41:27 local ⇒ +1:00). Otherwise the offset is
  learned from the first change seen between two requests. It is checked on every request and learned again when it
  stops fitting (daylight saving time).
* `tracker`: what to show and when, and when to read the page again.

### Scheduling
* **Limits enforced by the engine**, whatever the recipe says: at least 15 s between requests, at most 120 per hour,
  0–5 s of random jitter, backoff on failures (30 s doubling up to 5 min).
* **End of the track**, in order: the announced start of the next track (it includes planned gaps), else start +
  duration; the next request is 5 s after it. Upcoming tracks are **scheduled ahead** and shown on time without a
  request; the request after each change confirms it (live shows, schedule changes). About one request per track.
* **Track running over** (page unchanged after the expected end): 15 s, 30 s, then every 60 s.
* **Late page**: for 45 s after a scheduled change, a page still giving the previous track does not bring it back
  (Radio France's API is 6 to 34 s late), unless it gives that track an end still to come. After that, it is right.
* **Next entry ignored** (a jingle, a show) and no duration: other tracks may come before it, so its start is only the
  latest end. Read as when nothing is known, and once more 5 s after that start. FIP announces its evening show all
  afternoon.
* **Nothing known**: every 30 s (or the recipe's hint), slowing by half while nothing changes, up to 60 s.
* The title changes when the listener **hears** the new track: start + 3 s of estimated audio latency. Until then,
  gaps between tracks included, the previous title stays.

## 4. Not done yet
* **TODO, time zone.** Until then, a page that gives only start times (no duration, no next start) shows titles
  without their real start time until a track change has been seen. The learned UTC offset is kept in memory only.
  To resolve local times from the first fetch, in this order:
  1. the time zone of the station's country (Radio-Browser `countrycode`), for countries with a single one;
  2. an optional IANA `timezone` field in the recipe (e.g. `"Europe/Paris"`, never a fixed offset, which daylight
     saving time breaks), for countries with several; `recipe-check test` checks it against the fixture and
     `recipe-check run` suggests it;
  3. the current inference, as a last resort and to check 1 and 2 on every fetch.
  This also makes storing the learned offset unnecessary. If the page and the time zone disagree, the page wins.
  Recipes refuse unknown fields, so `timezone` and `delay` must be in schema 1 before any recipe is published.
* **TODO, provisional offset.** When a page gives only a start time, assume the track started less than about 12
  minutes ago: that leaves one offset, to confirm at the first change.
* **TODO, cached pages.** HTTP `Date` is when the page was generated, not when a cache served it: add the `Age`
  header to it.
* **TODO, drift.** A page's times are not when the listener hears the track: the station's playout clock can be off,
  and the delay from studio to speaker is often 5–30 s, while the engine assumes a fixed 3 s (`AUDIO_LATENCY`). To
  measure it:
  * on streams that also send ICY titles, compare their changes with the page's times;
  * otherwise, an optional `delay` field in the recipe, measured by the contributor.
  The time zone does not help here. The engine's own buffer can be measured instead of assumed.
* **TODO, station announcements.** Some stations send their own name as a title (seen: `RADIO 1 ROCK - ЕДНО РОК
  РАДИО`), and the history logs it as a track: `journalize_title` only skips a title that is exactly the
  station's name. Proposed: also skip one whose artist is the station's name.
* **TODO, unsplit status page titles.** Shoutcast always gives one string (`Artist - Title`), and so does Icecast when
  the source fills in `title` only. `Reporter::web_title` still sets `NowPlaying.track`, with no artist and the whole
  string as title, and `NowPlaying::parsed` takes a `track` as already split. So `tracks::parse` never runs: the
  history stores no artist (as `title_source = 'source'`, never re-parsed), and `covers::online_query`, which needs
  an artist, looks up no cover. Found by reading the code; no station checked. The same string in ICY is split.
* **TODO, other platform adapters.** Probed by hand on 2026-11-05 against real streams; station counts are from
  Radio-Browser (62,596 stations, `hidebroken`), French ones in brackets. All read without a key. In order of value:
  1. **RadioKing**, 382 (162): `listen.radioking.com/radio/{radio id}/stream/{stream id}`, or
     `www.radioking.com/play/{slug}/{stream id}` (321 stations on `radioking.com` alone, 145 French). The number in
     a `play/` URL is the stream id, not the radio id (the API answers 404 with it): the radio id is in the URL the
     redirects end on (`play.radioking.io/{slug}/{stream id}`, then `listen.radioking.com/radio/{radio id}/…`).
     `https://api.radioking.io/widgets/api/v1/radio/{radio id}/track/current`: `title`, `artist` (null or empty
     when the station names only the title), `album`, `started_at`, `end_at`, `duration`, `cover` (hosted by
     RadioKing), `default_cover`, `is_live`, `next_track`. **`next_track` is not a track** but a time, `end_at` plus
     one second: when to read the API again. There is no next track: `track/next`, `track/history` and the like
     answer 404. `end_at`, `next_track` and `duration` are null during live shows.
     Checked on 24 random stations (2026-11-05): 22 send ICY titles (the other two answer 401 and 404). The first
     metadata block is empty, and the title follows within a second. ICY and the API change at the same moment
     with the same text (`' - title'` in ICY when the API has no artist). So the adapter brings no new titles and
     almost no better split: only the track's start and end (a progress bar), the album when filled in, the cover
     and `is_live`. That is worth less than its rank here suggests.
     Timing, measured on 3 stations over 8 minutes (8 track changes, 2026-11-05): `duration` is `end_at` minus
     `started_at` within a second, and the next track starts at `end_at` unless a jingle the API does not list comes
     between (2 and 11 s seen). On two stations the ICY title changes 1 s after `started_at`; on the third, which
     played a 30 s ad on connect, 29 s after, every time. The API shows a new track 1 to 13 s after its start. So a
     progress bar can trust `duration`, but must start when the ICY title changes, not at `started_at`.
  2. **Triton / StreamTheWorld**, 2,814 (0): mount from `playerservices.streamtheworld.com/api/livestream-redirect/
     {MOUNT}.mp3` (drop the extension) or `{n}.live.streamtheworld.com:{port}/{MOUNT}`.
     `http://np.tritondigital.com/public/nowplaying?mountName={MOUNT}&numberToFetch=1&eventType=track`, **http
     only** (https timed out): XML `nowplaying-info` with `cue_title`, `track_artist_name`, `track_album_name`,
     `track_cover_url`, `cue_time_start` (ms). The list is empty for talk stations (Cadena SER) and some mounts, which
     the adapter must take as "nothing known", not as an error.
  3. **laut.fm**, 1,499 (7): `stream.laut.fm/{name}` or `{name}.stream.laut.fm/{name}`.
     `https://api.laut.fm/station/{name}/current_song`: `title`, `artist.name`, `album`, `length`, `started_at`,
     `ends_at`.
  4. **Radio.co**, 633 (6): `{s2,streams,streaming}.radio.co/{id}/listen`.
     `https://public.radio.co/stations/{id}/status`: `current_track.title` (artist and title in one string, as in
     ICY), `start_time`, `artwork_url_large`, `history`, `source.type` (`automated` or live). Little beyond the cover.

  These streams already send ICY titles (`icy-metaint: 16000`), so like AzuraCast the adapter adds what the
  platform has beyond it (artist and title apart, cover, timing; none of the endpoints above gives the next track) to the ICY
  title, matched the same way. Not probed yet:
  SonicPanel (`/cp/get_info.php?p={port}`, the port is in the stream URL), and ID3 timed metadata in HLS segments
  (4,053 `.m3u8` streams, 135 French, among them RTL and France Inter), which would belong in the audio engine next
  to ICY and Vorbis comments.

  **Zeno.fm needs no adapter** (2,727 stations, 11 French; tried and dropped on 2026-11-05). Its streams
  (`stream[-NNN].zeno.fm/{mount}`, redirected to `*.surfernetwork.com`) send ICY titles: 13 stations out of 13 tested
  (3 popular, 10 random) had `icy-metaint: 16000` and, when the station names its tracks, a real `StreamTitle`.
  Zeno also pushes the title as Server-Sent Events (`https://api.zeno.fm/mounts/metadata/subscribe/{mount}`:
  `{"mount", "streamTitle"}` on connect and at each change, a ping every 5 s), but that is the same text as the ICY
  title, and the 3 stations sending `" - "` or nothing in ICY sent nothing more there. No next track, start, length or
  cover either way: Zeno relays what the station's encoder sends. Two pitfalls when probing: Zeno answers HTTP 401 to
  a `Mozilla/5.0` User-Agent (which first made its streams look silent), and `StreamUrl` sometimes carries
  `&artist=…&album=…` (artist and album apart, worth reading in the ICY parser) but sometimes a bare number.

  **Other frequent stream hosts** in the same list (stations, French in brackets), besides the five above. The
  `icy-metaint` header was checked on one stream each for NRJ, Infomaniak, Revma, Radiojar, Securenet, Live365 and
  Airtime Pro: all send it (that says the server can send titles, not that they are filled in). So an adapter there
  would only add details to the ICY title; whether each one has a public API is not checked yet.
  Infomaniak and NRJ together carry over 1,500 French stations: the best French candidates for such an adapter,
  ahead of RadioKing.

  | Stations | French | Domain | What it is |
  |---:|---:|---|---|
  | 3,082 | 67 | *(bare IP address)* | self-hosted Icecast / Shoutcast, already covered by the status pages |
  | 1,029 | 747 | `infomaniak.ch` | Swiss host on Icecast (`*.ice.infomaniak.ch`), first in France |
  | 801 | 789 | `nrjaudio.fm` | NRJ group (NRJ, Chérie, Nostalgie, Rire & Chansons and their web radios) |
  | 793 | 0 | `securenetsystems.net` | US host |
  | 756 + 502 | 0 | `qtfm.cn`, `qingting.fm` | Qingting, China |
  | 672 | 0 | `streamguys1.com` | US CDN on Icecast |
  | 640 | 3 | `ihrhls.com` | iHeartRadio, HLS |
  | 571 | 12 | `hostingradio.ru` | Radio Record and Russian stations |
  | 508, 428, 359, 264, 237, 177 | ~30 | `radioca.st`, `asurahosting.com`, `fastcast4u.com`, `myradiostream.com`, `yesstreaming.net`, `shoutca.st` | low-cost hosts, usually Centova Cast or SonicPanel over Icecast / Shoutcast |
  | 387 | 0 | `leanstream.co` | Canadian stations (Rogers…) |
  | 380 | 5 | `radiojar.com` | online radio platform |
  | 351 | 1 | `akamaized.net` | CDN (Radio-Canada…) |
  | 336 | 0 | `live365.com` | online radio platform |
  | 262 | 54 | `revma.com` | streaming for stations (RCS…) |
  | 245 | 0 | `mdstrm.com` | Mediastream, Latin America, HLS |
  | 224 | 0 | `radioboss.fm` | RadioBOSS hosting |
  | 179 | 2 | `airtime.pro` | Airtime Pro, still running |
  | 54 | 2 | `radiolize.com` | Radiolize, hosted AzuraCast (`s{N}.radiolize.com/radio/{port}/radio.mp3`), already covered by the AzuraCast adapter; counted on 2027-01-01 (99,503 stations) |
* Detection from the station's homepage.
* **Push.** Proposed design, not final:
  * An optional `[push]` section in the recipe (`type = "sse"`, `url`). SSE first: it is plain HTTP, one way, and
    reconnects by itself. WebSocket later, if a station needs it.
  * An event is **only a trigger**: about 2 s later the page is read again, as usual. Its content is not used, since
    it can be late (Fréquence 7's push showed the previous track on its own site). Reading titles from the event
    (`[push.extract]`) can come later.
  * The 15 s floor between requests stays, and the page is still read every 3–5 minutes in case an event is missed.
  * Detection: a `Link: rel="mercure"` header, or a hub address in the HTML already fetched (Mercure is a protocol
    over SSE). A candidate is kept only if its events match title changes. Finding the others takes a real browser,
    once per station, in the contribution tools, never in the app. `recipe-check push` would test one.
  * Example, Fréquence 7 (address in the HTML, no `Link` header):
    `https://mercure.frequence7.net/.well-known/mercure?topic=https%3A%2F%2Fwww.frequence7.net%2Fcurrent-playlist`
* The element picker.
