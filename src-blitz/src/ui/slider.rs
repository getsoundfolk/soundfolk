// SPDX-License-Identifier: MPL-2.0
//! The volume: the mute button and a slider made of blocks (Blitz draws no range input).

use std::rc::Rc;

use dioxus_native::prelude::dioxus_html::geometry::WheelDelta;
use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;

use crate::icons::{VOLUME, VOLUME_OFF, icon};
use crate::player::player;
use crate::ui::button::Button;

/// One step of the wheel or of an arrow key.
const STEP: f32 = 0.01;

/// What a notch of the wheel is worth, in the pixels a touchpad sends.
const NOTCH: f64 = 100.0;

/// How far a wheel event goes, up or to the right, in the pixels a touchpad sends.
pub fn wheel_pixels(delta: WheelDelta) -> f64 {
    let notch = match delta {
        WheelDelta::Pixels(_) => 1.0,
        WheelDelta::Lines(_) => NOTCH,
        WheelDelta::Pages(_) => NOTCH * 3.0,
    };
    let delta = delta.strip_units();
    notch * if delta.y != 0.0 { delta.y } else { -delta.x }
}

/// The steps a wheel event makes (louder: up, or to the right) and the pixels carried over to the
/// next one: a touchpad sends many small moves, which add up (`wheel.ts`).
fn wheel_steps(carry: f64, delta: WheelDelta) -> (i32, f64) {
    let moved = wheel_pixels(delta);
    if moved == 0.0 {
        return (0, carry);
    }
    // A change of direction drops what was left over from the other way.
    let total = if carry * moved < 0.0 {
        moved
    } else {
        carry + moved
    };
    let steps = (total / NOTCH).trunc();
    if steps != 0.0 {
        (steps as i32, total - steps * NOTCH)
    } else if moved.abs() >= NOTCH / 2.0 {
        // A mouse notch never does nothing.
        (moved.signum() as i32, 0.0)
    } else {
        (0, total)
    }
}

/// The volume one step away, on a whole percent, as the Svelte app saves it.
fn stepped(volume: f32, by: f32) -> f32 {
    ((volume + by) * 100.0).round() / 100.0
}

/// A step louder or quieter, kept for the next launch.
fn step(by: f32) {
    // Not the volume drawn: several moves may come before the next drawing.
    player().set_volume(stepped(player().volume(), by));
    player().save_volume();
}

/// What the wheel does over the volume.
pub fn use_wheel() -> impl FnMut(WheelEvent) + Copy + 'static {
    let mut carry = use_signal(|| 0.0);
    move |e| {
        let (steps, left) = wheel_steps(*carry.peek(), e.delta());
        carry.set(left);
        if steps != 0 {
            step(steps as f32 * STEP);
        }
    }
}

#[component]
pub fn Speaker(class: &'static str, size: u32, muted: bool) -> Element {
    rsx! {
        Button {
            class,
            label: "Mute",
            title: if muted { "Unmute" } else { "Mute" },
            pressed: muted,
            icon: icon(if muted { VOLUME_OFF } else { VOLUME }, size, false),
            onpress: move |()| player().toggle_mute(),
        }
    }
}

#[component]
pub fn Slider(class: &'static str, volume: f32, muted: bool) -> Element {
    let mut mounted = use_signal(|| None::<Rc<MountedData>>);
    let mut dragging = use_signal(|| false);
    // The slider's width in pixels, read when a drag starts.
    let mut width = use_signal(|| 1.0f64);
    let percent = volume * 100.0;
    rsx! {
        div {
            class,
            role: "slider",
            tabindex: "0",
            "aria-label": "Volume",
            title: "Volume {percent:.0} %",
            "aria-valuemin": "0",
            "aria-valuemax": "100",
            "aria-valuenow": "{percent:.0}",
            "data-dragging": "{dragging}",
            "data-muted": "{muted}",
            onmounted: move |e| mounted.set(Some(e.data())),
            onpointerdown: move |e| async move {
                let Some(slider) = mounted() else { return };
                match slider.get_client_rect().await {
                    Ok(rect) if rect.size.width > 0.0 => width.set(rect.size.width),
                    Ok(_) => return,
                    Err(e) => return tracing::warn!("slider not measured: {e}"),
                }
                if let Err(e) = slider.set_pointer_capture(e.pointer_id()).await {
                    tracing::warn!("the drag stops at the slider's edge: {e}");
                }
                if let Err(e) = slider.set_focus(true).await {
                    tracing::warn!("the arrow keys do not reach the slider: {e}");
                }
                dragging.set(true);
                player().set_volume((e.element_coordinates().x / width()) as f32);
            },
            onpointermove: move |e| {
                if dragging() {
                    player().set_volume((e.element_coordinates().x / width()) as f32);
                }
            },
            onpointerup: move |_| {
                dragging.set(false);
                player().save_volume();
            },
            // Blitz takes the focus away from what it does not know to be a control.
            onclick: move |e| e.prevent_default(),
            onkeydown: move |e| match e.key() {
                Key::Named(NamedKey::ArrowRight | NamedKey::ArrowUp) => step(STEP),
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowDown) => step(-STEP),
                // Not a command while the slider has the focus (`shortcuts.ts`).
                Key::Character(text) if text == " " => e.prevent_default(),
                _ => {}
            },
            div { class: "track" }
            div { class: "fill", width: "{percent}%" }
            div { class: "knob", left: "{percent}%" }
        }
    }
}

#[component]
pub fn Volume(volume: f32, muted: bool) -> Element {
    let wheel = use_wheel();
    rsx! {
        div { class: "PlayerControls-volume", onwheel: wheel,
            Speaker { class: "PlayerControls-speaker", size: 20, muted }
            Slider { class: "slider", volume, muted }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{STEP, WheelDelta, stepped, wheel_steps};

    fn px(y: f64) -> WheelDelta {
        WheelDelta::pixels(0.0, y, 0.0)
    }

    #[test]
    fn steps_land_on_whole_percents() {
        let up = (0..3).fold(0.25, |volume, _| stepped(volume, STEP));
        assert_eq!(up, 0.28);
        assert_eq!(stepped(0.283, -STEP), 0.27);
    }

    #[test]
    fn a_mouse_notch_is_one_step() {
        assert_eq!(wheel_steps(0.0, WheelDelta::lines(0.0, 1.0, 0.0)), (1, 0.0));
        assert_eq!(
            wheel_steps(0.0, WheelDelta::lines(0.0, -1.0, 0.0)),
            (-1, 0.0)
        );
        // To the right, louder.
        assert_eq!(
            wheel_steps(0.0, WheelDelta::lines(-1.0, 0.0, 0.0)),
            (1, 0.0)
        );
        assert_eq!(
            wheel_steps(0.0, WheelDelta::lines(1.0, 0.0, 0.0)),
            (-1, 0.0)
        );
        // Never nothing.
        assert_eq!(wheel_steps(0.0, px(60.0)).0, 1);
    }

    #[test]
    fn small_touchpad_moves_add_up() {
        let (steps, _) = (0..10).fold((0, 0.0), |(steps, carry), _| {
            let (more, carry) = wheel_steps(carry, px(20.0));
            (steps + more, carry)
        });
        assert_eq!(steps, 2);
        // The other way, what was left over is dropped; no move changes nothing.
        assert_eq!(wheel_steps(40.0, px(-40.0)), (0, -40.0));
        assert_eq!(wheel_steps(30.0, px(0.0)), (0, 30.0));
    }
}
