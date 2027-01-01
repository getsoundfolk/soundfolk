# Ideas

Ideas worth keeping, not decided and not planned. Planned work is in [TODO.md](TODO.md).

## "Not for me" on tracks, and a fairer station score

**Goal:** know which stations play the most tracks I like and the fewest I don't.

- **Keep ♡, no thumbs up / thumbs down.** ♡ is also a bookmark (the "Liked" view). On a live stream a thumbs down
  cannot skip the track, so it only feeds the stats: a discreet "Not for me" in the track menu is enough. One row per
  track, like `likes`.
- **Count every play, not the station of the first like.** Today the station stats (`src-tauri/crates/core/src/db/stats.rs`) count
  likes by the station each track was liked on: a track liked on A, then played 20 times on B, gives B nothing. Joining
  `listening_history` with the likes and the "not for me" by `track_key` gives each station
  `(liked plays - disliked plays) / announced plays`, so a single opinion counts wherever the track is played.
- **Optional: leaving a station in the first seconds of a track** as an implicit signal, from the sessions and the
  history. Noisy (ads, talk, curiosity), so shown apart, never mixed with explicit opinions.

## Play on a Raspberry Pi, with Soundfolk as the remote

**Goal:** choose a station in Soundfolk on the computer, and hear it from a Raspberry Pi plugged into the stereo.

- **Send the stream's address to a network player, no arm64 build.** A Pi used as a radio usually has no screen: it
  keeps its own player, and Soundfolk only controls it.
- **MPD first.** Volumio and moOde are built on it, and its protocol is plain text over TCP 6600 (`clear`, `add <url>`,
  `play`, `setvol`, `currentsong`). It can announce itself on the local network (Zeroconf, `_mpd._tcp`).
- **Titles and history can keep working:** recipes and status pages don't need the audio stream, and MPD gives the ICY
  title of the others.
- **What is lost:** the audio engine's work (fast start, reconnection, precise error messages), since MPD reads the
  stream.
- **Later, maybe:** UPnP/DLNA and Chromecast reach more speakers, for much more work.

## Android TV

**Goal:** listen from the sofa: pick a favorite or a curated list, and the big screen shows the track and its cover.

- **The same APK as the future Android app, not a separate project.** It comes after the phone version.
- **The remote control is most of the work:** every control reachable with the arrow keys, in an order that follows the
  screen, with a clearly visible focus. Designing the Android interface this way from the start costs less than adding
  it later, and keyboard users on desktop benefit too.
- **Also needed:** larger text and fewer items per screen, and the TV entries of the manifest (`LEANBACK_LAUNCHER`,
  banner, touch screen not required).
- **Risk:** cheap TV boxes have little memory and sometimes an old WebView, so the interface may be slow or break on
  recent CSS. To test on a real one before promising anything.
