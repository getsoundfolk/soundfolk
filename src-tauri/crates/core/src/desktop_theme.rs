// SPDX-License-Identifier: MPL-2.0
//! The desktop's light or dark preference, for a toolkit that cannot tell it: a web view knows it,
//! winit does not on Linux. Read from the desktop portal, which GNOME, KDE and others fill.

/// Calls `changed` with whether the desktop prefers light, now and at each change, from a thread of
/// its own. Never called when the desktop does not say.
#[cfg(target_os = "linux")]
pub fn follow(changed: impl Fn(bool) + Send + 'static) {
    let run = move || {
        if let Err(e) = portal::follow(changed) {
            tracing::debug!("desktop theme unknown: {e}");
        }
    };
    let thread = std::thread::Builder::new().name("desktop-theme".into());
    if let Err(e) = thread.spawn(run) {
        tracing::warn!("desktop theme not followed: {e}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn follow(_changed: impl Fn(bool) + Send + 'static) {}

#[cfg(target_os = "linux")]
mod portal {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedValue, Value};

    const NAMESPACE: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    pub(super) fn follow(changed: impl Fn(bool)) -> zbus::Result<()> {
        let bus = Connection::session()?;
        let settings = Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )?;
        // Listened to before the first read: no change is missed in between.
        let changes =
            settings.receive_signal_with_args("SettingChanged", &[(0, NAMESPACE), (1, KEY)])?;
        // `Read` is the name older portals know.
        let now: OwnedValue = settings
            .call("ReadOne", &(NAMESPACE, KEY))
            .or_else(|_| settings.call("Read", &(NAMESPACE, KEY)))?;
        let tell = |value: &Value<'_>| {
            if let Some(light) = prefers_light(value) {
                changed(light);
            }
        };
        tell(&now);
        for change in changes {
            let (_, _, value): (String, String, OwnedValue) = change.body().deserialize()?;
            tell(&value);
        }
        Ok(())
    }

    /// 1 prefers dark, 2 light, 0 says nothing: light, as the web views take it. `Read` wraps the
    /// value once more.
    pub(super) fn prefers_light(value: &Value<'_>) -> Option<bool> {
        match value {
            Value::U32(scheme) => Some(*scheme != 1),
            Value::Value(inner) => prefers_light(inner),
            _ => None,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use zbus::zvariant::Value;

    use super::portal::prefers_light;

    #[test]
    fn only_a_dark_preference_is_dark() {
        assert_eq!(prefers_light(&Value::U32(1)), Some(false));
        assert_eq!(prefers_light(&Value::U32(2)), Some(true));
        assert_eq!(prefers_light(&Value::U32(0)), Some(true));
        let wrapped = Value::Value(Box::new(Value::U32(1)));
        assert_eq!(prefers_light(&wrapped), Some(false));
        assert_eq!(prefers_light(&Value::from("dark")), None);
    }
}
