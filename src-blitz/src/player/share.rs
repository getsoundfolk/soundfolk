// SPDX-License-Identifier: MPL-2.0
//! Share links (docs/16-sharing.md): those made here, and what the ones received name.

use soundfolk_core::catalog::Station;
use soundfolk_core::curated_lists;
use soundfolk_core::player::{is_catalog_id, resolve};
use soundfolk_core::share::{self, ShareOut, Shared, SharedLink};

use super::stations::done;
use super::{Playable, Player};

/// A link ready to send.
#[derive(Debug)]
pub struct Offer {
    /// What it shares: the name of a station or of a list.
    pub name: String,
    /// The track it says was on air.
    pub track: Option<String>,
    pub out: ShareOut,
}

/// Who sent a link, as they typed it, and what was on air then.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Note {
    pub from: Option<String>,
    pub track: Option<String>,
}

impl From<&SharedLink> for Note {
    fn from(link: &SharedLink) -> Self {
        Self {
            from: link.from.clone(),
            track: link.track.clone(),
        }
    }
}

impl Note {
    pub fn lines(&self) -> Vec<String> {
        let from = self.from.as_ref().map(|from| format!("From {from}"));
        let track = self.track.as_ref().map(|track| match &self.from {
            Some(from) => format!("{from} was listening to {track}"),
            None => format!("On air when the link was made: {track}"),
        });
        from.into_iter().chain(track).collect()
    }
}

/// What a station is shared as: by its ID when the catalog has it, else by its name and its stream.
pub fn shared_of(station: &Playable) -> Shared {
    if is_catalog_id(&station.id) {
        Shared::Station {
            id: station.id.to_ascii_lowercase(),
        }
    } else {
        Shared::PersonalStation {
            name: station.name.clone(),
            url: station.url.clone(),
        }
    }
}

/// What a link tells of the stations added by hand, when it has or looked up any.
pub fn notice(out: &ShareOut) -> Option<String> {
    let found = matches!(out.item, Shared::Station { .. });
    let said = match (out.addresses, out.looked_up) {
        (0, 1..) if found => {
            "Found in Radio-Browser by its stream address: the link names the catalog station, \
             without your address."
        }
        (0, _) => return None,
        (_, 1..) => {
            "Looked up in Radio-Browser by its stream address, and not found there: the stream \
             address goes in the link."
        }
        (1, 0) => "The stream address goes in the link.",
        (count, 0) => {
            return Some(format!(
                "The addresses of {count} stations added by hand go in the link."
            ));
        }
    };
    Some(said.into())
}

/// Whether a text may be a share link: a web or `soundfolk://` address, or a station's ID.
fn like_a_link(text: &str) -> bool {
    let scheme = |s: &str| {
        ["https", "http", "soundfolk"]
            .iter()
            .any(|known| s.eq_ignore_ascii_case(known))
    };
    let address = text
        .split_once("://")
        .is_some_and(|(before, rest)| scheme(before) && !rest.is_empty());
    (address && !text.contains(char::is_whitespace)) || is_catalog_id(text)
}

/// How many bytes two texts have in common, character by character.
fn common<'a>(a: impl Iterator<Item = char> + 'a, b: impl Iterator<Item = char> + 'a) -> usize {
    a.zip(b)
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

/// What may be a link in what a paste put in a text field: Blitz only tells the text before, and
/// after.
pub fn pasted<'a>(before: &str, after: &'a str) -> Option<&'a str> {
    let start = common(before.chars(), after.chars());
    let end = common(before[start..].chars().rev(), after[start..].chars().rev());
    let added = &after[start..after.len() - end];
    // Typed.
    added.chars().nth(1)?;
    // Where it went is not sure when its ends are also those of what was there.
    let end = common(before.chars().rev(), after.chars().rev());
    let start = {
        let (before, after) = (&before[..before.len() - end], &after[..after.len() - end]);
        common(before.chars(), after.chars())
    };
    let other = &after[start..after.len() - end];
    let found = [added, other, after].map(str::trim);
    found.into_iter().find(|text| like_a_link(text))
}

impl Player {
    /// The `soundfolk://` link opened from outside since the last call, if any.
    pub fn take_link(&self) -> Option<String> {
        self.app.opened_link().take()
    }

    /// Makes the link for a station or a list.
    pub async fn offer(
        &self,
        name: String,
        item: Shared,
        track: Option<String>,
    ) -> Result<Offer, String> {
        let app = self.app.clone();
        done(async move {
            let out = share::make(&app, item, track.clone()).await?;
            Ok(Offer { name, track, out })
        })
        .await
    }

    /// A station as the catalog has it; `None` when it no longer does.
    pub async fn find_station(&self, id: String) -> Result<Option<Station>, String> {
        let catalog = self.app.catalog().clone();
        done(async move { Ok(catalog.station(&id).await?) }).await
    }

    /// Those of these stations the catalog still has.
    pub async fn find_stations(&self, ids: Vec<String>) -> Result<Vec<Station>, String> {
        let catalog = self.app.catalog().clone();
        done(async move { Ok(catalog.stations(&ids).await?) }).await
    }

    /// The station of the catalog with this stream.
    pub async fn find_stream(&self, url: String) -> Option<Station> {
        let catalog = self.app.catalog().clone();
        let found = done(async move { Ok(catalog.by_stream(&url).await?) }).await;
        found.unwrap_or_else(|e| {
            // Only a hint that the station is also there.
            tracing::info!("stream not looked up: {e}");
            None
        })
    }

    /// Whether this list is published, maybe since the last daily download.
    pub async fn find_list(&self, id: String) -> bool {
        let app = self.app.clone();
        let found = done(async move {
            if app.lists().get(&id).is_none()
                && let Err(e) = curated_lists::refresh_now(&app).await
            {
                tracing::warn!("lists not downloaded: {e}");
            }
            Ok(app.lists().get(&id).is_some())
        });
        found.await.unwrap_or(false)
    }

    /// How to play a station of the history, known by its ID only.
    pub async fn resolve(&self, id: String, name: Option<String>) -> Result<Playable, String> {
        let app = self.app.clone();
        done(async move {
            let found = resolve(app.db(), app.catalog().as_ref(), id, name).await?;
            Ok(Playable {
                id: found.id,
                name: found.name,
                url: found.url,
                genre: found.genre,
                homepage: None,
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_catalogs_stations_are_shared_by_their_id() {
        let station = |id: &str| Playable {
            id: id.into(),
            name: "FIP".into(),
            url: "https://a.org/live".into(),
            genre: None,
            homepage: None,
        };
        let id = "960CF833-0601-11E8-AE97-52543BE04C81";
        let shared = Shared::Station {
            id: id.to_lowercase(),
        };
        assert_eq!(shared_of(&station(id)), shared);
        let shared = Shared::PersonalStation {
            name: "FIP".into(),
            url: "https://a.org/live".into(),
        };
        assert_eq!(shared_of(&station("user:1")), shared);
    }

    fn out(item: Shared, addresses: usize, looked_up: usize) -> ShareOut {
        ShareOut {
            url: String::new(),
            item,
            addresses,
            looked_up,
            qr: None,
            qr_modules: 0,
        }
    }

    #[test]
    fn what_a_link_tells_of_my_stations_is_said() {
        let catalog = || Shared::Station { id: "x".into() };
        let mine = || Shared::PersonalStation {
            name: String::new(),
            url: String::new(),
        };
        let said = |out: ShareOut| notice(&out).unwrap_or_default();
        assert_eq!(said(out(catalog(), 0, 0)), "");
        assert!(said(out(catalog(), 0, 1)).starts_with("Found in Radio-Browser"));
        assert!(said(out(mine(), 1, 1)).contains("not found there"));
        assert_eq!(
            said(out(mine(), 1, 0)),
            "The stream address goes in the link."
        );
        assert!(said(out(mine(), 3, 0)).starts_with("The addresses of 3 stations"));
    }

    #[test]
    fn a_link_says_who_sent_it_and_what_was_on_air() {
        let said = |from: Option<&str>, track: Option<&str>| {
            Note {
                from: from.map(Into::into),
                track: track.map(Into::into),
            }
            .lines()
        };
        assert!(said(None, None).is_empty());
        assert_eq!(said(Some("Ana"), None), ["From Ana"]);
        assert_eq!(
            said(Some("Ana"), Some("Air - Sexy Boy")),
            ["From Ana", "Ana was listening to Air - Sexy Boy"]
        );
        assert_eq!(
            said(None, Some("Air - Sexy Boy")),
            ["On air when the link was made: Air - Sexy Boy"]
        );
    }

    #[test]
    fn a_link_pasted_in_a_text_is_found() {
        let link = "https://getsoundfolk.github.io/s/#x";
        assert_eq!(pasted("", link), Some(link));
        // At the start, at the end, and over what was there.
        assert_eq!(pasted("h", &format!("{link}h")), Some(link));
        assert_eq!(pasted("h", &format!("h{link}")), Some(link));
        assert_eq!(pasted("jazz", link), Some(link));
        assert_eq!(pasted("é", &format!("é{link}")), Some(link));
        let app = "soundfolk://s/#x";
        assert_eq!(pasted("", &format!(" {app}\n")), Some(app));
        let id = "960cf833-0601-11e8-ae97-52543be04c81";
        assert_eq!(pasted("", id), Some(id));
        // Typed, taken away, or something else.
        assert_eq!(pasted("https://a.or", "https://a.org"), None);
        assert_eq!(pasted(link, ""), None);
        for text in ["jazz", "https://", "two https://a.org", "ftp://a.org"] {
            assert_eq!(pasted("", text), None, "{text}");
        }
    }
}
