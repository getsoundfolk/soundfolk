# Ideas

Ideas worth keeping, not decided and not planned. Planned work is in [TODO.md](TODO.md).

## "Not for me" on tracks, and a fairer station score

**Goal:** know which stations play the most tracks I like and the fewest I don't.

- **Keep ♡, no thumbs up / thumbs down.** ♡ is also a bookmark (the "Liked" view). On a live stream a thumbs down
  cannot skip the track, so it only feeds the stats: a discreet "Not for me" in the track menu is enough. One row per
  track, like `likes`.
- **Count every play, not the station of the first like.** Today the station stats (`src-tauri/src/db/stats.rs`) count
  likes by the station each track was liked on: a track liked on A, then played 20 times on B, gives B nothing. Joining
  `listening_history` with the likes and the "not for me" by `track_key` gives each station
  `(liked plays - disliked plays) / announced plays`, so a single opinion counts wherever the track is played.
- **Optional: leaving a station in the first seconds of a track** as an implicit signal, from the sessions and the
  history. Noisy (ads, talk, curiosity), so shown apart, never mixed with explicit opinions.
