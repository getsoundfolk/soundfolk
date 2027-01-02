# 🏛️ Technical Architecture

## 1. Stack overview
Soundfolk strictly decouples the user interface, the performance-critical logic and the data.

```
┌───────────────────────────────────────────────┐
│         Svelte 5 frontend + CSS Modules       │
│            (UI, reactive state, runes)        │
└──────────────────────▲────────────────────────┘
                       │ Tauri IPC (commands & events)
┌──────────────────────▼────────────────────────┐
│        Tauri app (commands, windows)          │
├───────────────────────────────────────────────┤
│           soundfolk-core (Rust)               │
│ ┌──────────────┐ ┌───────────┐ ┌────────────┐ │
│ │ Audio engine │ │  Catalog  │ │   Local    │ │
│ │ (Symphonia / │ │ (Catalog- │ │  database  │ │
│ │  CPAL)       │ │  Source)  │ │ (rusqlite) │ │
│ └──────┬───────┘ └─────┬─────┘ └────────────┘ │
└────────┼───────────────┼──────────────────────┘
         │               │
   HTTP/ICY streams   Radio-Browser API
```

## 2. Layers

### Frontend (Svelte 5)
* **Runes** (`$state`, `$derived`) for fine-grained, modern reactivity. Shared player state lives in
  `src/lib/player.svelte.ts`.
* **CSS Modules** for strict per-component style isolation (no heavy CSS framework).
* All backend calls go through one typed client, `src/lib/api.ts`. Its commands, their types and the
  events' payloads come from `src/lib/bindings.ts`, generated from the Rust code by
  [tauri-specta](https://github.com/specta-rs/tauri-specta) (`src-tauri/src/bindings.rs`).

### Core (`src-tauri/crates/core`) and the two apps
`soundfolk-core` holds everything but the window, and knows no toolkit. Two apps are built on it:

| | Tauri app (`src-tauri/src`, `src/`) | Blitz app (`src-blitz`) |
|---|---|---|
| Interface | Svelte 5 in the system's web view | Dioxus components drawn by [Blitz](https://github.com/DioxusLabs/blitz), no web view |
| Status | the published app | experimental, Linux only, not published |
| Build | `npm run tauri build` | `cargo build --release --manifest-path src-blitz/Cargo.toml` |
| Files (§5) | `soundfolk` folders | `soundfolk-blitz` folders, never the same database |

* **`App`** (`app.rs`) is a handle to the services (database, player, covers…), cheap to clone. `startup.rs` opens,
  starts and ends them, in the same order for both apps.
* **`Host`** (`app.rs`) is what an app provides: showing its window, quitting, running a job on the main thread,
  taking in the events.
* **`Event`** (`events.rs`) is what the core announces: the Tauri app forwards it to the web view under its name, the Blitz
  app updates the state its window draws (`src-blitz/src/player.rs`).
* **Two binaries, not two Cargo features:** the checks run with `--all-features`, which two exclusive toolkits could not
  pass. `src-blitz` is also a workspace of its own, so that its pre-release crates stay out of the lock file,
  the audits and the releases of the published app.
* **One set of styles:** `src-blitz/build.rs` takes `src/app.css` and the CSS modules it needs from `src/`, and
  prefixes each class with its module. `src-blitz/src/ui/blitz.css` adds what Blitz lacks (range inputs,
  placeholders). Blitz never matches `:focus-visible` and presses no button from the keyboard: `scope.rs` and
  `ui/button.rs` make up for it. `ui/keys.rs` has the shortcuts and the arrow keys of `shortcuts.ts` and `a11y.ts`;
  `shell.rs` catches those pressed while nothing has the focus, which Blitz does not give to the page.
* **What opens over the window:** Blitz has no `<dialog>` and shows no `title`. `ui/overlay.rs` draws one menu and one
  sheet, with the share panel over it, at the root of the page, out of reach of the scrolling panels, and looks after their focus; `ui/tips.rs` shows
  the `title` of what is under the pointer. Images come as `data:` addresses, so the page reaches no network: PNG, JPEG,
  GIF, WebP and SVG are drawn, ICO and BMP are not.
* **Lists put in order by hand:** `ui/reorder.rs` is the handle, the drag and the arrows, for the favorites and the
  ordered sources of the settings.
* **The stations of the listener:** adding one (`stations::add_personal`, which tests its stream), naming one
  (`stations::rename`), and preparing a recipe to edit or to share (`now_playing/share.rs`) are in the core. Each app only
  opens the editor, the browser and the clipboard.
* **Discover:** sorting and searching the curated lists (`curated_lists.rs`) and the tries of *Surprise me*
  (`catalog/surprise.rs`) are in the core. The Tauri app shares the draw of the stations, and keeps its own sorting,
  search and tries in TypeScript. `ui/lists.rs` has the rows, the cards and the screen of a list.
* **Share links** (`16-sharing.md`): making and reading them is in the core (`share.rs`). Blitz does not say that a text
  was pasted, so `player/share.rs` finds the link in what the search field gained. A `soundfolk://` link comes as an
  argument; a second launch hands it over through `instance.sock`. The Blitz app registers no scheme, and takes no link
  dropped on its window.
* **The sites of a track:** the list of `trackLinks.ts` is copied in `player/services.rs`, and a test compares the two.
  `ui/countries.rs` names the countries of the stats, which the web view does for the Tauri app.
* **The picture of the player:** the core downloads the cover or the logo (`Covers::inline`: public addresses only, 4 MiB
  at most). Blitz keeps every image it loads, decoded, until the window closes, so `ui/picture.rs` decodes each one in
  a document of its own, thrown away at once, reduces it, and hands only that to the page.
* **The mini player:** `shell.rs` has one window at a time, the main one or the mini player (`mini.rs`, `ui/mini.rs`), and
  opens the new one before it drops the other. The sizes, the corners and the settings are those of the Tauri app
  (`src-tauri/src/mini.rs`). `ui/kept.rs` holds the tab, the open list and the search while the main window is away. Its
  corners are square, since the software renderer draws opaque windows only, and the first corner it opens in may be
  under a panel, since winit does not tell the work area. Wayland lets no app place its window nor keep it on top.
  Nor does it say that a window is minimized, or let the app bring it back: a second launch opens the window again,
  unless it has the focus. The icon hides the window only if the compositor still asks for its frames, and opens it
  again otherwise; its menu offers to hide it in both cases.

### Backend (Rust & Tauri v2)
* **Performance & safety:** memory management and intensive I/O without a garbage collector.
* **Audio facade:** the desktop engine (100 % Rust) is isolated behind the `AudioEngine` trait; mobile will provide
  native engines behind the same trait through conditional compilation (`#[cfg(...)]`). See `04-audio-engine.md`.
* **Async commands:** Tauri commands are `async` so that opening an audio device or a network call never freezes the
  window.

### Data & persistence
* **Local SQLite** through `rusqlite` (statically compiled with the `bundled` feature, so there is no system
  dependency), in **WAL** mode for fast, non-blocking reads and writes.
* The local database holds **the user's own data**: favorites, listening history, personal stations and settings.
  It does not hold the catalog, which is queried online (playing a radio requires a network anyway).

## 3. Catalog
* The rest of the app only talks to the `CatalogSource` trait (`search`, `count_click`). Today's implementation is the
  public Radio-Browser API: the mirrors are the addresses of `all.api.radio-browser.info` (a DNS lookup, as the API
  documentation asks), requests carry an explicit `User-Agent`, and the UI delays searches by 300 ms to spare the API.
  A click is sent to one mirror, never retried elsewhere: each mirror counts a listener once a day on its own.
* A station is never silently hidden: stations whose last check failed (which can be a false negative) are shown with
  a warning and ranked after healthy ones. HLS stations, which the engine cannot play yet, are left out of the results; since
  that shortens pages, a search fetches up to three catalog pages to fill one and returns the offset of the next page.
* **Click counting** goes **straight from the client** to Radio-Browser. Their API counts at most one click per IP,
  per station and per day, so an intermediary would make every user look like a single IP. It runs after playback has
  started, never on the critical path, and never for personal stations.

## 4. Privacy
* Click counting sends the station UUID and, as with any HTTP request, the IP address. It is on by default, with a
  notice at the first play and a setting to turn it off. Nothing is sent before the notice has been shown.
* Personal stations never leave the device.
* Catalog searches are sent to the Radio-Browser API.
* The update check (desktop, `updates.rs`) downloads `latest.json` from the latest GitHub Release once a day while
  its setting is on; nightlies and packaged copies never check (05 §4).

## 5. Files on disk
The app identifier is `io.github.getsoundfolk.soundfolk` (Flathub-style, after the `getsoundfolk` GitHub organisation;
never to be changed once released). Folders are named `soundfolk` rather than after it, through
`app.appDirectoriesOverride` in `tauri.conf.json`, so the `app_*_dir` path APIs, Tauri itself and plugins all use them:

| | Settings and recipes (`$CONFIG`) | Database and web view data (`$DATA`, `$LOCALDATA`) | Cache |
|---|---|---|---|
| Linux | `~/.config/soundfolk` | `~/.local/share/soundfolk` | `~/.cache/soundfolk` |
| macOS | `~/Library/Application Support/soundfolk` | same | `~/Library/Caches/soundfolk` |
| Windows | `%APPDATA%\soundfolk` | `%APPDATA%\soundfolk`, `%LOCALAPPDATA%\soundfolk` | `%LOCALAPPDATA%\soundfolk` |

* `soundfolk.db` (SQLite, WAL) is in the data folder; local recipes are in `<settings>/recipes`, next to
  `recipe.schema.json`.
* On macOS the web view keeps its data where WebKit decides (per bundle identifier), not in these folders.
* The Blitz app has the same layout under `soundfolk-blitz`, with `instance.sock` and `lock` in the data folder: a second
  launch opens the window of the first and gives it its link.
* Under Flatpak these folders are inside the sandbox (`~/.var/app/io.github.getsoundfolk.soundfolk/…`).

## 6. Memory
The target is **under 50 MB while playing with the window closed**: an app left in the notification area should
cost less than a browser tab, and much less than an Electron player. With the window open, WebKit's processes come
on top; that cost is accepted while the user looks at the app.

**On Linux, since 2027-01-01, closing the main window only hides it** (`windows.rs`, `keep`): it shows again in
less than 0.1 s, where starting WebKit took 0.9 s on an idle machine and over 2 s on a busy one, half a second of it
with nothing drawn. The price is WebKit's two processes, ~90 MiB (PSS), kept once the window has been opened: the
target is then only met by a launch at login (`--hidden`) whose window was never opened. The hidden page uses no CPU
at rest (none counted over 10 s). The rest of this section measures a window really closed, as it still is when its page
was given up after repeated crashes, and on Windows and macOS.

`.github/scripts/measure-memory.sh [-w seconds] [pid]` adds up the app process and every process it started. The
figure kept is **PSS + Swap** of the whole tree: RSS counts each shared library again in every process, and swapped
pages are still the app's memory.

Measured on 2026-11-11 (release build of `1a34174`, Linux x86_64, X11, WebKitGTK 4.1), playing an AAC stream at
64 kbit/s, after one minute of playback, mean over two minutes (24 samples, peak within 0.2 MB):

| Situation | soundfolk | Web process | Network process | **Total (PSS)** | RSS total |
|---|---|---|---|---|---|
| Launched at login (`--hidden`), window never opened | 41.3 | — | — | **41.3 MiB** ✅ | 77 MiB |
| Window open | 65.6 | 77.6 | 12.0 | **155.1 MiB** | 429 MiB |
| Window closed after being open | 66.9 | — | — | **68.5 MiB** ❌ | 174 MiB |

* Closing the window frees the web process (`windows.rs`), and ten seconds after the last window is gone
  `memory.rs` stops WebKit's network process (12 MB; WebKit starts a new one with the next web view) and trims the
  heap. That took this line from 79.4 to 68.5 MiB; opening and closing the window three more times adds ~3 MiB.
* What the app process still keeps after a window, compared with a launch at login (+26 MiB): ~9 MiB of Mesa
  (`libLLVM`, `libgallium`) loaded for WebKit's GL rendering and never unloaded, ~6 MiB of WebKit and JavaScriptCore
  code pages, ~10 MiB of heap still in use (`malloc_trim` gives back less than 1 MiB). Code pages are clean: the
  kernel can drop them under pressure. Only a launch at login meets the target.
* **On Linux the web views are drawn without the GPU** (`windows::software_rendering`, WebKit's hardware
  acceleration policy set to *never*): ~22 MiB less while a window is open, nothing once it is closed (Mesa is
  loaded anyway). Measured back to back, in the same conditions: 156–157 MiB open instead of 179, 77 MiB closed
  either way. No cost measured at rest, and none seen by hand (scrolling a long search, station sheets, the mini
  player); the interface barely animates. `SOUNDFOLK_GPU_RENDERING=1` gives the GPU back, for a user whose display
  suffers from it. The policy must be in place before a web view loads its first page: set afterwards (all that
  `with_webview` allows, since wry loads the page while it builds the view), WebKit 2.52 stops delivering the mouse
  wheel to the page. WebKit reads `WEBKIT_DISABLE_COMPOSITING_MODE` once, when its first settings are made, so `run`
  sets the variable, makes a settings object and removes the variable at once: no program the app starts inherits it.
* PSS splits a shared library between the processes that map it: the same run reads ~5 MiB more when no other
  WebKitGTK program is running (46 instead of 41 MiB launched at login, all of it `libwebkit2gtk` pages). Compare
  figures measured in the same conditions, back to back.
* How it was measured, without touching the instance in use: an isolated run under `dbus-run-session`, with
  `XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` pointing at a copy of the data, a minimal
  `org.kde.StatusNotifierWatcher` on that bus (without one the window opens even with `--hidden`), playback started
  through MPRIS (`org.mpris.MediaPlayer2.Player.Play` plays the last station) and the window closed with
  `wmctrl -c`.

### The Blitz app
Measured on 2027-01-01 with the nightly of that day, both apps at once, on the same local stream, under Xvfb (so without a GPU),
five to ten seconds after each step: compare the two columns with each other, not with the table above.

| Situation (PSS + Swap) | Blitz app | Tauri app |
|---|---|---|
| Hidden, stopped | 20.1 MiB | 27.7 MiB |
| Hidden, playing | 28.6 MiB | 34.7 MiB |
| Window open | **44.7 MiB** | 146.6 MiB |
| Window closed after being open | **40.8 MiB** ✅ | 78.2 MiB ❌ |

The last two lines are those of the third opening; the first one reads 0.4 to 0.7 MiB less for Blitz, 2 to 4 MiB less
for Tauri. The Blitz app does less (no lists or stats when this was measured), so part of the gap would go with them.

This table predates the covers of the Blitz app. Measured on 2027-01-02, window open and playing, one run, same conditions:
39.3 MiB for the version of the table, 48.9 MiB with a cover. Twenty covers in a row, one every two seconds, bring it to
61 MiB, where it levels off (60.8, 61.0 then 61.1 MiB over the last fourteen seconds).

With the station details, the user's own stations and the recipe tools, later the same day and in the same way: 51.0 MiB with
a cover, 51.7 with the details of the station open, 52.0 once they have been opened six times, against 40.2 MiB for the
version of the table in that run.

With the curated lists, same day and same way, one run: 51.1 MiB with Listen open, 52.3 on Discover with its four lists
loaded, 52.6 with a list open, 52.5 once it has been opened six times.

With the stats and the sharing, same day and same way, two runs. The first: 55.0 MiB on History, 56.0 on its stats, 56.4
once they have been opened six times. The second: 52.6 MiB with Listen open, 54.6 with a link and its QR code, 54.9 once
six have been made.

With the mini player, same day and same way, two runs: 52.6 MiB with the main window on Listen; in its place, 51.5 to
55.7 MiB with the mini player, 53.3 once it is made compact. Going back and forth levels off: 56.4 MiB at the 11th
opening, 56.6 at the 21st.
