// SPDX-License-Identifier: MPL-2.0
//! Where a menu or a tip opens: next to an element, over everything else.

use blitz_dom::{BaseDocument, NodeId};

/// Between the element and what opens next to it, and what is left free at the window's edge.
const GAP: f64 = 4.0;
const MARGIN: f64 = 8.0;

/// The style that puts a fixed box next to `x`, `y`, `width`, `height` in a window of this size: on
/// the side with more room, lined up with the edge that leaves it the most.
fn beside((x, y, width, height): (f64, f64, f64, f64), window: (f64, f64)) -> String {
    let (right, bottom) = (x + width, y + height);
    let across = if x + right > window.0 {
        format!("right: {}px;", window.0 - right)
    } else {
        format!("left: {x}px;")
    };
    let below = window.1 - bottom;
    if below >= y {
        let room = below - GAP - MARGIN;
        format!("{across} top: {}px; max-height: {room}px;", bottom + GAP)
    } else {
        let room = y - GAP - MARGIN;
        let up = window.1 - y + GAP;
        format!("{across} bottom: {up}px; max-height: {room}px;")
    }
}

/// The size of the window, in CSS pixels.
fn window(doc: &BaseDocument) -> (f64, f64) {
    let viewport = doc.viewport();
    let (width, height) = viewport.window_size;
    let scale = viewport.scale_f64();
    (f64::from(width) / scale, f64::from(height) / scale)
}

pub fn beside_node(doc: &BaseDocument, node: NodeId) -> Option<String> {
    let rect = doc.get_client_bounding_rect(node)?;
    Some(beside(
        (rect.x, rect.y, rect.width, rect.height),
        window(doc),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (f64, f64) = (480.0, 720.0);

    #[test]
    fn it_opens_on_the_side_with_more_room() {
        assert_eq!(
            beside((430.0, 100.0, 32.0, 32.0), WINDOW),
            "right: 18px; top: 136px; max-height: 576px;"
        );
        assert_eq!(
            beside((430.0, 600.0, 32.0, 32.0), WINDOW),
            "right: 18px; bottom: 124px; max-height: 588px;"
        );
    }

    #[test]
    fn on_the_left_it_starts_with_the_element() {
        assert_eq!(
            beside((10.0, 0.0, 32.0, 32.0), WINDOW),
            "left: 10px; top: 36px; max-height: 676px;"
        );
    }
}
