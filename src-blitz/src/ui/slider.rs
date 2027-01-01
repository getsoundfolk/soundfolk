// SPDX-License-Identifier: MPL-2.0
//! The volume: the mute button and a slider made of blocks (Blitz draws no range input).

use std::rc::Rc;

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;

use crate::icons::{VOLUME, VOLUME_OFF, icon};
use crate::player::player;
use crate::ui::button::Button;

/// One step of the wheel or of an arrow key.
const STEP: f32 = 0.01;

/// The volume one step away, on a whole percent, as the Svelte app saves it.
fn stepped(volume: f32, by: f32) -> f32 {
    ((volume + by) * 100.0).round() / 100.0
}

#[component]
pub fn Volume(volume: f32, muted: bool) -> Element {
    let mut mounted = use_signal(|| None::<Rc<MountedData>>);
    let mut dragging = use_signal(|| false);
    // The slider's width in pixels, read when a drag starts.
    let mut width = use_signal(|| 1.0f64);
    let step = move |by: f32| {
        player().set_volume(stepped(volume, by));
        player().save_volume();
    };
    let percent = volume * 100.0;
    rsx! {
        div { class: "PlayerControls-volume",
            onwheel: move |e| step(if e.delta().strip_units().y > 0.0 { STEP } else { -STEP }),
            Button {
                class: "PlayerControls-speaker",
                label: "Mute",
                pressed: muted,
                icon: icon(if muted { VOLUME_OFF } else { VOLUME }, 20, false),
                onpress: move |()| player().toggle_mute(),
            }
            div {
                class: "slider",
                role: "slider",
                tabindex: "0",
                "aria-label": "Volume",
                "aria-valuemin": "0",
                "aria-valuemax": "100",
                "aria-valuenow": "{percent:.0}",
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
                    _ => {}
                },
                div { class: "track" }
                div { class: "fill", width: "{percent}%" }
                div { class: "knob", left: "{percent}%" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{STEP, stepped};

    #[test]
    fn steps_land_on_whole_percents() {
        let up = (0..3).fold(0.25, |volume, _| stepped(volume, STEP));
        assert_eq!(up, 0.28);
        assert_eq!(stepped(0.283, -STEP), 0.27);
    }
}
