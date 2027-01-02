// SPDX-License-Identifier: MPL-2.0
//! Where the mini player's window goes, and its two sizes (`src-tauri/src/mini.rs`).

use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::monitor::MonitorHandle;
use winit::window::Window;

type Position = PhysicalPosition<i32>;
type Size = PhysicalSize<u32>;

const FULL: LogicalSize<f64> = LogicalSize::new(560.0, 180.0);
const COMPACT: LogicalSize<f64> = LogicalSize::new(320.0, 88.0);
/// Gap to the screen's edges the first time it opens.
const MARGIN: f64 = 24.0;

pub fn size(compact: bool) -> LogicalSize<f64> {
    if compact { COMPACT } else { FULL }
}

/// A screen, in physical pixels. One left of or above the primary one has a negative origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub origin: Position,
    pub size: Size,
    pub scale: f64,
}

impl Display {
    pub fn of(monitor: &MonitorHandle) -> Option<Self> {
        Some(Self {
            origin: monitor.position()?,
            size: monitor.current_video_mode()?.size(),
            scale: monitor.scale_factor(),
        })
    }

    fn contains(&self, p: Position) -> bool {
        let Self { origin, size, .. } = self;
        (origin.x..origin.x + size.width as i32).contains(&p.x)
            && (origin.y..origin.y + size.height as i32).contains(&p.y)
    }
}

/// `x,y` in physical pixels, as [`position_text`] wrote it.
pub fn parse_position(text: &str) -> Option<Position> {
    let (x, y) = text.split_once(',')?;
    Some(Position::new(
        x.trim().parse().ok()?,
        y.trim().parse().ok()?,
    ))
}

pub fn position_text(p: Position) -> String {
    format!("{},{}", p.x, p.y)
}

/// Where it was left, if its middle is still on a display (one may have been unplugged since), else
/// the bottom-right corner of `home`.
pub fn placement(
    saved: Option<Position>,
    size: LogicalSize<f64>,
    displays: &[Display],
    home: Option<Display>,
) -> Option<Position> {
    let kept = |p: &Position| {
        displays.iter().any(|display| {
            let size: PhysicalSize<i32> = size.to_physical(display.scale);
            display.contains(Position::new(p.x + size.width / 2, p.y + size.height / 2))
        })
    };
    saved.filter(kept).or_else(|| {
        let Display {
            origin,
            size: screen,
            scale,
        } = home?;
        let px = |logical: f64| (logical * scale).round() as i32;
        Some(Position::new(
            origin.x + screen.width as i32 - px(size.width + MARGIN),
            origin.y + screen.height as i32 - px(size.height + MARGIN),
        ))
    })
}

/// Top-left corner for a window going from `old` to `new` size, so that it keeps to the screen
/// edges it is near: made compact in the bottom-right corner, it stays in that corner. Decided per
/// axis by the half of the display its middle is in, so that shrinking then growing back returns
/// it to the same spot.
pub fn anchored(position: Position, old: Size, new: Size, display: Display) -> Position {
    let axis = |p: i32, old: u32, new: u32, start: i32, length: u32| {
        if 2 * p + old as i32 > 2 * start + length as i32 {
            p + old as i32 - new as i32
        } else {
            p
        }
    };
    let Display { origin, size, .. } = display;
    Position::new(
        axis(position.x, old.width, new.width, origin.x, size.width),
        axis(position.y, old.height, new.height, origin.y, size.height),
    )
}

/// Gives the window its full or compact size, and keeps it near the same edges. Returns the size
/// when it is there at once, without an event (Wayland).
pub fn resize(window: &dyn Window, compact: bool) -> Option<Size> {
    let new: Size = size(compact).to_physical(window.scale_factor());
    // Read before the resize: the old size is gone after it.
    let display = window.current_monitor().as_ref().and_then(Display::of);
    let moved = match (window.outer_position(), display) {
        (Ok(position), Some(display)) => {
            Some(anchored(position, window.outer_size(), new, display))
        }
        _ => None,
    };
    // The limits are lifted for the resize, then set to the new size.
    window.set_min_surface_size(None);
    window.set_max_surface_size(None);
    let done = window.request_surface_size(new.into());
    window.set_min_surface_size(Some(new.into()));
    window.set_max_surface_size(Some(new.into()));
    if let Some(position) = moved {
        window.set_outer_position(position.into());
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: fn(i32, i32) -> Position = Position::new;

    fn display(x: i32, scale: f64) -> Display {
        Display {
            origin: AT(x, 0),
            size: Size::new(1920, 1080),
            scale,
        }
    }

    #[test]
    fn reads_the_saved_position() {
        assert_eq!(parse_position("120,64"), Some(AT(120, 64)));
        assert_eq!(
            parse_position(&position_text(AT(-1800, -200))),
            Some(AT(-1800, -200))
        );
        assert_eq!(parse_position("garbage"), None);
        assert_eq!(parse_position("12,"), None);
    }

    #[test]
    fn it_opens_where_it_was_left_while_that_is_on_a_display() {
        let (primary, left) = (display(0, 1.0), display(-1920, 1.0));
        let corner = Some(AT(1336, 876));
        let place = |saved, displays: &[Display]| placement(saved, FULL, displays, Some(primary));
        assert_eq!(place(None, &[primary]), corner);
        assert_eq!(place(Some(AT(100, 50)), &[primary]), Some(AT(100, 50)));
        let away = Some(AT(-1000, 50));
        assert_eq!(place(away, &[primary, left]), away);
        // That display is gone.
        assert_eq!(place(away, &[primary]), corner);
        // Its corner is on the display, its middle is not.
        assert_eq!(place(Some(AT(1800, 100)), &[primary]), corner);
        // The right edge belongs to the next display.
        assert_eq!(place(Some(AT(1640, 100)), &[primary]), corner);
    }

    #[test]
    fn the_corner_counts_in_the_pixels_of_its_display() {
        let dense = display(0, 2.0);
        assert_eq!(
            placement(None, COMPACT, &[dense], Some(dense)),
            Some(AT(1920 - 688, 1080 - 224))
        );
        // Wayland tells no display: the compositor places the window.
        assert_eq!(placement(None, FULL, &[], None), None);
    }

    #[test]
    fn resizing_keeps_the_nearest_edges() {
        let (full, small) = (Size::new(560, 180), Size::new(320, 88));
        let (primary, left) = (display(0, 1.0), display(-1920, 1.0));
        let shrink = |p, display| anchored(p, full, small, display);
        // Bottom-right: the right and bottom edges stay.
        assert_eq!(shrink(AT(1336, 876), primary), AT(1576, 968));
        // Top-left: nothing moves.
        assert_eq!(shrink(AT(24, 24), primary), AT(24, 24));
        // Top-right: only the right edge stays.
        assert_eq!(shrink(AT(1336, 24), primary), AT(1576, 24));
        assert_eq!(shrink(AT(-584, 876), left), AT(-344, 968));
        // Shrinking then growing back is a round trip.
        for p in [AT(1336, 876), AT(24, 24), AT(900, 300)] {
            assert_eq!(anchored(shrink(p, primary), small, full, primary), p);
        }
    }
}
