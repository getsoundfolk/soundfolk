// SPDX-License-Identifier: MPL-2.0
// Dates as the history shows them.

/** A date SQLite stored (UTC, without a zone marker: `2026-11-10 08:30:00`). */
export const utc = (sqlite: string) => new Date(`${sqlite.replace(' ', 'T')}Z`);

// Made once: WebKit takes about half a millisecond to make a formatter, which the `toLocale…String`
// methods do on each call, and the history shows hundreds of dates.
const clock = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
const day = new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' });

/** `format` throws on an invalid date, where `toLocale…String` says so. */
const shown = (format: Intl.DateTimeFormat, date: Date) =>
  Number.isNaN(date.getTime()) ? String(date) : format.format(date);

/** The time of day, in the local language. */
export const clockTime = (date: Date) => shown(clock, date);

/** The heading of a day in the history: Today, Yesterday, or the date in the local language. */
export function dayLabel(date: Date, today: Date): string {
  const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  if (date.toDateString() === today.toDateString()) return 'Today';
  if (date.toDateString() === yesterday.toDateString()) return 'Yesterday';
  return shown(day, date);
}
