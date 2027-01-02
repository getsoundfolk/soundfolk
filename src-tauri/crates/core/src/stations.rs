// SPDX-License-Identifier: MPL-2.0
//! The listener's own stations, added by their address (private, never sent), and the names given
//! to any station.

use crate::app::App;
use crate::audio::{self, Url};
use crate::db::{Database, PersonalStation};
use crate::error::AppResult;
use crate::state::{spawn_blocking, with_db};

/// Adds a station from a URL (direct stream, `.m3u` or `.pls`). The stream is **tested**
/// (connection, detection, first decoded packet) before being saved. A station received in a
/// share link (`from_link`) may only reach public addresses, then and later (16 §6.2).
pub async fn add_personal(
    db: &Database,
    url: &str,
    name: &str,
    from_link: bool,
) -> AppResult<PersonalStation> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err("A station needs a name.".to_owned().into());
    }
    let url: Url = url
        .trim()
        .parse()
        .map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("Unsupported protocol: {}", url.scheme()).into());
    }

    let stream = audio::resolve_stream_url(url, from_link).await?;
    let handle = tokio::runtime::Handle::current();
    let probed = stream.clone();
    spawn_blocking(move || audio::probe_stream(&probed, &handle, from_link))
        .await
        .map_err(|e| format!("Stream test interrupted: {e}"))??;

    with_db(db, move |db| {
        Ok(if from_link {
            db.add_personal_station_from_link(&name, stream.as_str())?
        } else {
            db.add_personal_station(&name, stream.as_str(), None)?
        })
    })
    .await
}

/// Names a station; a blank or missing name gives it back its own. Returns the name kept. The
/// media controls follow at once when the station is on air. Uses the database: never on the async
/// runtime.
pub fn rename(app: &App, station_id: &str, name: Option<&str>) -> AppResult<Option<String>> {
    let kept = app.db().set_station_name(station_id, name)?;
    let on_air = app.player().station();
    if on_air.is_some_and(|s| s.id == station_id) {
        app.covers().rename(kept.clone());
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;
    use crate::app::{testing, Paths};
    use crate::state::runtime;

    /// A server that answers every request with this response; its address.
    fn serve(response: Vec<u8>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let _ = client.read(&mut [0u8; 1024]);
                let _ = client.write_all(&response);
            }
        });
        format!("http://{address}/live")
    }

    /// One second of 16 kHz mono silence, as an endless WAV stream.
    fn wav() -> Vec<u8> {
        let mut response = b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\n\r\n".to_vec();
        response.extend(b"RIFF\xff\xff\xff\x7fWAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\0\xf0\x7f");
        response.resize(response.len() + 32_000, 0);
        response
    }

    #[test]
    fn a_station_is_kept_once_its_stream_plays() {
        let (app, _) = testing::app(Paths::default());
        let url = serve(wav());
        let added = runtime()
            .block_on(add_personal(
                app.db(),
                &format!(" {url} "),
                " My radio ",
                false,
            ))
            .unwrap();
        assert_eq!((added.name.as_str(), &added.stream_url), ("My radio", &url));
        assert_eq!(app.db().list_personal_stations().unwrap().len(), 1);
    }

    #[test]
    fn a_station_that_does_not_play_is_refused() {
        let (app, _) = testing::app(Paths::default());
        let page = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nok";
        let (page, audio) = (serve(page.to_vec()), serve(wav()));
        for (url, name, from_link, said) in [
            (audio.as_str(), " ", false, "needs a name"),
            ("radio", "x", false, "Invalid URL"),
            (
                "ftp://example.org/live",
                "x",
                false,
                "Unsupported protocol: ftp",
            ),
            (page.as_str(), "x", false, ""),
            // Received in a link: it may not reach the local network.
            (audio.as_str(), "x", true, ""),
        ] {
            let refused = runtime().block_on(add_personal(app.db(), url, name, from_link));
            let error = refused.unwrap_err().to_string();
            assert!(error.contains(said), "{url}: {error}");
        }
        assert!(app.db().list_personal_stations().unwrap().is_empty());
    }
}
