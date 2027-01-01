// SPDX-License-Identifier: MPL-2.0
//! The line icons (the shapes of `Icon.svelte`) and the default art, as SVG text.

use std::f64::consts::TAU;

pub const PLAY: &str = r#"<path d="M6 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L7.5 3.64A1 1 0 0 0 6 4.5z" fill="currentColor"/>"#;
pub const PAUSE: &str = r#"<rect x="6" y="4" width="4" height="16" rx="1" fill="currentColor"/> <rect x="14" y="4" width="4" height="16" rx="1" fill="currentColor"/>"#;
pub const PREVIOUS: &str =
    r#"<path d="M19 20 9 12l10-8z" fill="currentColor"/> <path d="M5 19V5"/>"#;
pub const NEXT: &str = r#"<path d="m5 4 10 8-10 8z" fill="currentColor"/> <path d="M19 5v14"/>"#;
pub const STAR: &str = r#"<path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z"/>"#;
pub const VOLUME: &str = r#"<path d="M11 5 6 9H3v6h3l5 4z" fill="currentColor"/><path d="M15.5 9.5a3.5 3.5 0 0 1 0 5"/><path d="M18.5 6.5a7.5 7.5 0 0 1 0 11"/>"#;
pub const VOLUME_OFF: &str =
    r#"<path d="M11 5 6 9H3v6h3l5 4z" fill="currentColor"/><path d="m16 9 5 6m0-6-5 6"/>"#;

pub const HEART: &str = r#"<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>"#;
pub const BACK: &str = r#"<path d="m15 18-6-6 6-6"/>"#;
pub const SETTINGS: &str = r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#;

/// An icon of `size` pixels in the color of the text around it.
pub fn icon(shape: &str, size: u32, filled: bool) -> String {
    let fill = if filled { "currentColor" } else { "none" };
    format!(
        r#"<svg viewBox="0 0 24 24" width="{size}" height="{size}" fill="{fill}" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">{shape}</svg>"#
    )
}

/// Soundfolk's default art, the waves of `Waves.svelte`. Colors and widths are written out: Blitz
/// reads neither `var()` nor `vector-effect` in an SVG.
pub fn waves() -> String {
    const SIZE: i32 = 1500;
    let wave = |shift: i32| {
        let dx = f64::from(shift * 52);
        let points: Vec<String> = (-100..=SIZE + 100)
            .step_by(30)
            .map(|x| {
                let y =
                    747.0 + dx * 0.39 + 277.0 * (TAU * (f64::from(x) - dx - 500.0) / 1160.0).cos();
                format!("{x},{y:.1}")
            })
            .collect();
        format!("M{}", points.join("L"))
    };
    let white: String = (-8..=12)
        .filter(|shift| *shift != 0)
        .map(|shift| format!(r#"<path d="{}"/>"#, wave(shift)))
        .collect();
    format!(
        r##"<svg viewBox="0 0 {SIZE} {SIZE}"><rect width="{SIZE}" height="{SIZE}" fill="#3d3d40"/><g fill="none" stroke="#fff" stroke-opacity="0.62" stroke-width="10">{white}</g><path d="{}" fill="none" stroke="#ea580c" stroke-width="27"/></svg>"##,
        wave(0)
    )
}
