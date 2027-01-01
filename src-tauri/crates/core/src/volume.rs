// SPDX-License-Identifier: MPL-2.0
//! The volume, the mute and the *Constant volume* setting (`docs/11-loudness.md`). The measuring and
//! the gain are in `audio::loudness`, the levels learned in `db::loudness`.

use std::sync::Mutex;

use crate::app::App;
use crate::audio::AudioEngine;
use crate::db::{settings, Database};
use crate::error::AppResult;
use crate::events::Event;
use crate::state::with_db;

pub fn constant_volume(db: &Database) -> bool {
    db.flag(settings::CONSTANT_VOLUME).unwrap_or_else(|e| {
        tracing::warn!("constant volume setting not read: {e}");
        settings::CONSTANT_VOLUME.default
    })
}

/// Saves the *Constant volume* setting, and applies it to the station playing.
pub async fn set_constant_volume(app: &App, enabled: bool) -> AppResult<()> {
    with_db(app.db(), move |db| {
        Ok(db.set_flag(settings::CONSTANT_VOLUME, enabled)?)
    })
    .await?;
    app.player().engine().set_normalize(enabled);
    Ok(())
}

/// Gain *Constant volume* applies to the station playing, dB, rounded; `None` when it is off or
/// nothing plays.
pub fn level_adjustment(app: &App) -> Option<i32> {
    let gain = app.player().engine().level_adjustment();
    gain.map(|db| db.round() as i32)
}

/// The slider level and the mute. Held here rather than in a window: the tray mutes too, and the
/// main window and the mini player must show the same thing.
#[derive(Default)]
pub struct Sound(Mutex<SoundLevel>);

#[derive(Default)]
struct SoundLevel {
    /// Slider position, `None` until a window sets it: the engine then plays at full gain.
    level: Option<f32>,
    muted: bool,
}

impl Sound {
    fn lock(&self) -> std::sync::MutexGuard<'_, SoundLevel> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn muted(&self) -> bool {
        self.lock().muted
    }
}

/// The slider moved: the level is kept, and heard unless the sound is muted. Unmuting is the
/// window's call (moving the slider does it), not this one's: a window that opens sets its
/// level, and must not bring back a sound the tray cut.
pub fn set_level(app: &App, level: f32) -> AppResult<()> {
    if !level.is_finite() {
        return Err("Invalid volume".to_owned().into());
    }
    let Some(audio) = app.try_player() else {
        return Ok(());
    };
    // Held while the engine changes, so that a mute from the tray cannot come in between
    let mut s = app.sound().lock();
    s.level = Some(level);
    if !s.muted {
        audio.engine().set_volume(level)?;
    }
    Ok(())
}

/// Cuts the sound or brings it back, and tells the windows and the tray menu.
pub fn mute(app: &App, muted: bool) -> AppResult<()> {
    set_muted_with(app, |_| muted).map(|_| ())
}

/// Sets the mute to `choose(current)` under one lock, so that two quick toggles cannot both read
/// the same value, then tells the windows and the tray menu. Returns the new mute.
fn set_muted_with(app: &App, choose: impl FnOnce(bool) -> bool) -> AppResult<bool> {
    let Some(audio) = app.try_player() else {
        return Ok(false);
    };
    let muted = {
        let mut s = app.sound().lock();
        let muted = choose(s.muted);
        s.muted = muted;
        audio
            .engine()
            .set_volume(if muted { 0.0 } else { s.level.unwrap_or(1.0) })?;
        muted
    };
    app.emit(Event::Muted(muted));
    Ok(muted)
}

/// The tray's Mute / Unmute.
pub fn toggle_mute(app: &App) {
    if let Err(e) = set_muted_with(app, |muted| !muted) {
        tracing::warn!("mute not toggled: {e}");
    }
}

/// Volume kept by [`save`], or `None` if the user never moved the slider.
pub async fn saved(db: &Database) -> AppResult<Option<f32>> {
    let saved = with_db(db, |db| Ok(db.text(settings::VOLUME)?)).await?;
    let saved = saved.and_then(|v| v.parse::<f32>().ok());
    Ok(saved.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0)))
}

/// Remembers the volume for the next launch. Called once the slider is released, not on every
/// step of a drag: concurrent commands could otherwise land out of order and keep a stale value.
pub async fn save(db: &Database, volume: f32) -> AppResult<()> {
    if !volume.is_finite() {
        return Err("Invalid volume".to_owned().into());
    }
    let volume = volume.clamp(0.0, 1.0).to_string();
    with_db(db, move |db| Ok(db.set_text(settings::VOLUME, &volume)?)).await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app::testing;
    use crate::audio::DesktopAudioEngine;
    use crate::now_playing::WebTitles;
    use crate::player::AudioState;
    use crate::recipes::Recipes;

    #[test]
    fn a_window_setting_its_level_leaves_the_mute() {
        let (app, log) = testing::app(Default::default());
        let recipes = Arc::new(Recipes::new(None));
        let web = Arc::new(WebTitles::new(recipes, true, Box::new(|_| {})));
        let engine = DesktopAudioEngine::new(Arc::new(|_| {}), Arc::new(|_| {}), web);
        app.set_player(AudioState::new(engine, Arc::default()));

        mute(&app, true).unwrap();
        set_level(&app, 0.4).unwrap();
        assert!(app.sound().muted());
        toggle_mute(&app);
        assert!(!app.sound().muted());
        assert_eq!(app.sound().lock().level, Some(0.4));
        assert_eq!(log.take(), ["player:muted true", "player:muted false"]);
        assert!(set_level(&app, f32::NAN).is_err());
    }
}
