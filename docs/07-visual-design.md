# 🎨 Visual Design

How Soundfolk looks: colors, type, icons, spacing and motion. [06-ui-principles.md](06-ui-principles.md) says what
the interface shows and where; this document says how it is drawn. The tokens live in `src/app.css`; components use
them through their CSS Modules and never hard-code a color.

The direction is a quiet tuner: neutral surfaces, one warm dial light, nothing that competes with the sound.

---

## 1. Themes
* **System, Light or Dark**, chosen in Settings › Appearance. *System* follows the desktop through
  `prefers-color-scheme`.
* The choice is stored in the webview's local storage. `src/lib/theme.ts` always sets `data-theme` on `<html>` to
  `light` or `dark` before the first render; for *System* it reads `prefers-color-scheme` and follows its changes.
* Dark is the default in `:root`; the light values live once, under `:root[data-theme='light']`. The CSS has no
  `prefers-color-scheme` query of its own.
* The main window opens in the theme last shown, which the backend keeps (`src-tauri/src/windows.rs`): its
  background and `data-theme` are set before the page loads, so nothing flashes. Changing `--color-bg` means
  changing its copy there; a test compares them.
* Every color is a `--color-*` token defined for both themes. A new token is added to both blocks.

## 2. Color
* **One neutral ramp per theme** for surfaces, from `--color-bg` to `--color-surface-control`. A raised element
  takes the next step of the ramp rather than a shadow or a tint.
* **Hairline borders:** the primary text color at low opacity (`--color-border` … `--color-border-hover`), so they
  read the same on every surface.
* **Three text roles:** `--color-text` (names, titles), `--color-text-soft` / `--color-text-muted` (secondary
  information), `--color-text-subtle` (hints, timestamps). `--color-disabled` only for disabled controls.
* **Orange is rare.** `--color-accent` (`#c2410c`) appears only on:
  * the play button, while stopped: orange means "playing is one click away". While a station plays, Pause is
    neutral grey, like every secondary action. Green only says a connection or availability, when needed;
  * the selected tab;
  * the station on air (a small lamp before its name);
  * the highest value of each chart.

  Everything else — chips, links, toggles, secondary buttons — stays neutral. When orange is used as text or as an
  icon on a surface, use `--color-accent-text` (`#f97316` in the dark theme, 6.3:1 on a surface; `#c2410c` in the light one).
  On the accent, `--color-on-accent` is white in both themes. The brand orange `#ea580c` (the logo's) is not the
  interface's: white on it only reaches 3.6:1, short of WCAG AA for text, so buttons use the darker `#c2410c`
  (5.2:1) in both themes. A brand color need not be an accessible interface color.
* **The same colors on desktop and mobile; only the interactive state changes.** `--color-accent-hover`
  (`#9a3412` light, 7.3:1 with white; `#cc4a0e` dark, 4.6:1) is the hover state on desktop and the pressed state on
  touch screens. On mobile, hover styles go under `@media (hover: hover)`, so that a tapped button does not stay
  lit, and the same colors move to `:active`.
* **Status colors** (success, info, warning, error, danger) are toned to sit inside the ramp: a tinted background, a
  border and a text color per status, never a saturated fill except for a destructive confirm button.
* `--color-like` is reserved for the heart of a liked track.
* **Default art.** With neither an album cover nor a station logo, the player and the mini player show Soundfolk's
  waves (`Waves.svelte`): an orange sine wave among white copies of it, on charcoal. Its colors are the brand tokens
  (`--color-brand`, `--color-brand-ink`, `--color-brand-line`), the same in both themes and never used elsewhere.

## 3. Type
* **System font stack** (`system-ui`, `-apple-system`, `Segoe UI`): the app looks native on each desktop and ships
  no font.
* **Two weights:** 400 for text, 500 for emphasis (names, headings, the selected item). No bold, no uppercase
  tracked labels. One exception: the players' leading line (the station, the compact mini player's title) is
  semibold, 600, so that it leads over the track title under it (§6).
* **A short size scale** in `rem`: `0.6875`, `0.75`, `0.8125`, `0.875`, `1`, `1.125`, `1.25`, plus `0.9375` for the
  players only (the track title, the mini player's station). `0.8125rem` and `0.75rem` carry most of the
  interface; reach for a new size only if none of these fits.
* **Tabular figures** everywhere (`font-variant-numeric: tabular-nums` on `:root`), so counts, durations and
  bitrates line up.

## 4. Icons
* **Line icons only**, from `src/lib/components/Icon.svelte`: Lucide paths inlined (ISC license), no icon package.
* One stroke (1.5) and a default size of 16 px; `filled` fills the shape for an active state (a starred station, a
  liked track).
* Icons are decorative (`aria-hidden`): the button around them carries the label. No emoji or text glyphs (`★`,
  `×`, `⋯`) as icons in the interface.
* A button holding an icon centers it and spaces it from a label next to it (`:where(button:has(> svg))` in
  `app.css`).
* To add an icon: add its name to `IconName` and its Lucide path to the component.

## 5. Spacing and shape
* **Spacing on a 4 px grid** (`0.25rem` steps): paddings, gaps and margins are multiples of 4 px.
* **Radii on a scale:** `0.375rem` (small controls, chips), `0.5rem` (rows, buttons, inputs), `0.75rem` (cards,
  sheets, tiles); `999px` for pills and `50%` for round buttons.
* Tiles in a grid have equal heights (Discover).
* **Fixed widths:** nothing moves sideways because of content. A panel that scrolls keeps its scrollbar's room
  (`scrollbar-gutter: stable`), so typing a search or opening a short list does not widen it. A panel that rarely
  scrolls (the station sheet) or says so otherwise (the mini player's fading list) shows no scrollbar at all
  (`scrollbar-width: none`) rather than a blank strip; buttons whose label
  changes (Finding…, Play/Pause) keep their width.

## 6. Long text
* **The player** gives each piece its line, beside a 112 px cover. **The station leads** (1 rem, semibold, one line):
  the listener chose it, it stays while tracks come and go, and a poor name can be renamed. Under it, the **title**
  of the track on air (0.9375 rem, medium, two lines before the ellipsis), then the **artist** (secondary) and what
  is **up next** (smaller still). A source title that is a file name, a jingle or an identifier thus never takes the
  first line, and nothing is cleaned up to hide it. Without a title, the station alone, in the same place. Play, between
  previous and next favorite (quiet icons: they change the station, not the track, as in the mini player, the tray
  and the media keys), and a short volume slider sit below, still beside the cover, so the large cover costs no height. Each button ends the
  line it acts on: ⓘ the station's (it opens its sheet), ♡ the track's (it is the track that is liked); the other
  lines keep the whole width. Mini player and settings act on the app, not on the station: they sit at the end of
  the tab bar. There is no larger "now playing" screen for the cover to grow into.
* **The mini player** (its own always-on-top window, which replaces the main one) follows the same order from the
  same code (`onAir.svelte.ts`): station, title, artist over the cover at full size; station, then "title – artist"
  on one line beside a small one when compact; the full text in `title`. Artist and title come apart from the source
  when it gives them that way, otherwise as the history split them; a title the history did not log (a jingle) is
  shown whole, and a title that only repeats the station's name is no track.
* **Changing station:** the new station's name shows at once, with *Connecting…*; the previous title, artist, up next
  and cover are hidden until something comes for the new station (`onAir.svelte.ts` keeps each with the station it
  came for), so the new station never seems to play the old track.
* **Track notifications and History** stay centered on tracks: their job is the track, not the listening.
* **Track titles in History** wrap to two lines before the ellipsis, the artist on the line below.
* Station names, list names and secondary lines stay on **one line** with an ellipsis.
* **The player's status line** shows only what the controls do not: *Connecting…*, *Reconnecting…*, an error.
  *Playing*, *Paused* and *Stopped* are said by the play button and the title, and stay for screen readers only.
* Wherever text can be cut, its element carries the full text in `title`.
* No scrolling text (marquee): it loops, which §7 rules out.

## 7. Motion
* One easing curve, `--ease`, and short durations: `--duration-fast` (150 ms) for hover and state changes,
  `--duration-slow` (300 ms) for a cover fading in.
* Motion confirms an action; it never loops or pulses for attention.
* Every animation has a `prefers-reduced-motion: reduce` fallback that removes it.

## 8. Choices against common requests
Feedback on other music and radio players (Play Store, Reddit, GitHub; a synthesis without sources, so hypotheses)
asks for a few things Soundfolk deliberately does not do:
* **A pure black dark theme.** The dark background stays a near-black grey (`#121213`): it limits the halo of light
  text on black and leaves room for a ramp of raised surfaces. A `data-theme='black'` variant can come with the mobile
  clients, where OLED screens make it worthwhile.
* **Bitrate and codec badges on rows** ("128k MP3", "FLAC"). Lists keep to the human badges of
  [06-ui-principles.md](06-ui-principles.md) §5 (*HD*, *ad-free*…); technical details stay in the station sheet.
* **Soft shadows under cover art.** A raised element takes the next step of the ramp (§2), not a shadow.

The same feedback confirms choices already made: no promotional content, the play button as the single focal point,
covers with 8 px corners, one-pixel low-opacity borders, filters as chips on the results.

## 9. Checklist for a new screen or component
Stylelint (`npm run lint:css`, `stylelint.config.js`) checks the boxes it can: literal colors and durations
outside the tokens, radii, weights and sizes off their scales, uppercase, a transition or animation with no
reduced-motion fallback, a scrolling panel without a stable gutter. An exception says why in a
`stylelint-disable-next-line … -- why` comment (the players' 600, the QR code on white).

- [ ] Colors only through `--color-*` tokens, tried in both themes.
- [ ] No orange outside the four uses of §2.
- [ ] Text that can be cut has its full text in `title`; track titles get two lines (§6).
- [ ] Sizes, weights and radii from the scales above.
- [ ] Widths do not change with content: scrolling panels have `scrollbar-gutter: stable` (§5).
- [ ] Icons from `Icon.svelte`, with a label on the button.
- [ ] Hover and focus visible (`--color-focus`), reduced motion respected.
