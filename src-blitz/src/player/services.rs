// SPDX-License-Identifier: MPL-2.0
//! The sites a track of the history can be looked for on (`trackLinks.ts`, `trackServices`): plain
//! search pages, opened in the browser. No account, no API.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;

use soundfolk_core::audio::Url;
use soundfolk_core::db::Database;
use soundfolk_core::error::AppResult;
use soundfolk_core::state;
use soundfolk_core::track_services::{self, CustomService};

use super::Player;
use super::stations::done;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group {
    Listen,
    Buy,
    Learn,
}

/// The groups of the settings: their name, and what is in them.
pub const GROUPS: [(Group, &str, &str); 3] = [
    (Group::Listen, "Listen", "Streaming services and video"),
    (
        Group::Buy,
        "Buy",
        "Downloads without DRM, paid to the artist or label",
    ),
    (
        Group::Learn,
        "Learn more",
        "Credits, pressings, lyrics, samples, reviews, concerts",
    ),
];

/// A site of the catalog.
pub struct Site {
    /// Kept in the settings: never rename one.
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    /// Its search page, `{query}` standing for the track.
    address: &'static str,
}

const fn site(id: &'static str, name: &'static str, group: Group, address: &'static str) -> Site {
    Site {
        id,
        name,
        group,
        address,
    }
}

/// The sites of `trackLinks.ts`, which says why others are left out.
pub const CATALOG: &[Site] = &[
    site(
        "youtube",
        "YouTube",
        Group::Listen,
        "https://www.youtube.com/results?search_query={query}",
    ),
    site(
        "youtube-music",
        "YouTube Music",
        Group::Listen,
        "https://music.youtube.com/search?q={query}",
    ),
    site(
        "spotify",
        "Spotify",
        Group::Listen,
        "https://open.spotify.com/search/{query}",
    ),
    site(
        "deezer",
        "Deezer",
        Group::Listen,
        "https://www.deezer.com/search/{query}",
    ),
    site(
        "apple-music",
        "Apple Music",
        Group::Listen,
        "https://music.apple.com/search?term={query}",
    ),
    site(
        "tidal",
        "Tidal",
        Group::Listen,
        "https://listen.tidal.com/search?q={query}",
    ),
    site(
        "qobuz",
        "Qobuz",
        Group::Listen,
        "https://play.qobuz.com/search?q={query}",
    ),
    site(
        "amazon-music",
        "Amazon Music",
        Group::Listen,
        "https://music.amazon.com/search/{query}",
    ),
    site(
        "soundcloud",
        "SoundCloud",
        Group::Listen,
        "https://soundcloud.com/search?q={query}",
    ),
    site(
        "mixcloud",
        "Mixcloud",
        Group::Listen,
        "https://www.mixcloud.com/search/?q={query}",
    ),
    site(
        "bandcamp",
        "Bandcamp",
        Group::Buy,
        "https://bandcamp.com/search?q={query}",
    ),
    site(
        "beatport",
        "Beatport",
        Group::Buy,
        "https://www.beatport.com/search?q={query}",
    ),
    site(
        "traxsource",
        "Traxsource",
        Group::Buy,
        "https://www.traxsource.com/search?term={query}",
    ),
    site(
        "discogs",
        "Discogs",
        Group::Learn,
        "https://www.discogs.com/search/?q={query}&type=all",
    ),
    site(
        "musicbrainz",
        "MusicBrainz",
        Group::Learn,
        "https://musicbrainz.org/search?query={query}&type=recording&method=indexed",
    ),
    site(
        "lastfm",
        "Last.fm",
        Group::Learn,
        "https://www.last.fm/search?q={query}",
    ),
    site(
        "genius",
        "Genius",
        Group::Learn,
        "https://genius.com/search?q={query}",
    ),
    site(
        "whosampled",
        "WhoSampled",
        Group::Learn,
        "https://www.whosampled.com/search/?q={query}",
    ),
    site(
        "rateyourmusic",
        "Rate Your Music",
        Group::Learn,
        "https://rateyourmusic.com/search?searchterm={query}&searchtype=z",
    ),
    site(
        "allmusic",
        "AllMusic",
        Group::Learn,
        "https://www.allmusic.com/search/all/{query}",
    ),
    site(
        "setlistfm",
        "setlist.fm",
        Group::Learn,
        "https://www.setlist.fm/search?query={query}",
    ),
];

/// In the menu until the user picks theirs.
const DEFAULT: [&str; 7] = [
    "youtube",
    "youtube-music",
    "spotify",
    "deezer",
    "apple-music",
    "bandcamp",
    "discogs",
];

const PLACEHOLDER: &str = "{query}";
const MAX_NAME: usize = 40;

/// The search page of a site for this text, encoded as `encodeURIComponent` does.
pub fn address(template: &str, text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    template.replacen(PLACEHOLDER, &encoded, 1)
}

/// What is wrong with a site being added, while it is typed. The core checks it again.
pub fn problem(name: &str, template: &str) -> Option<&'static str> {
    const LOGIN: &str = "The address needs a site name, without login";
    let (name, template) = (name.trim(), template.trim());
    if name.is_empty() {
        return Some("Give the site a name");
    }
    if name.chars().count() > MAX_NAME {
        return Some("The name must be at most 40 characters");
    }
    let Some(rest) = template.strip_prefix("https://") else {
        return Some("The address must start with https://");
    };
    if template.matches(PLACEHOLDER).count() != 1 {
        return Some("Put {query} once where the search goes");
    }
    if rest.starts_with('/') {
        return Some(LOGIN);
    }
    let Ok(url) = address(template, "test").parse::<Url>() else {
        return Some("This address is not valid");
    };
    let open = url.username().is_empty() && url.password().is_none();
    (!open || url.host_str().is_none_or(str::is_empty)).then_some(LOGIN)
}

/// The sites of the track menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Services {
    /// Those ticked, mine included. One may no longer exist.
    ids: Vec<String>,
    /// The user's own.
    pub custom: Vec<CustomService>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            ids: DEFAULT.map(String::from).into(),
            custom: Vec::new(),
        }
    }
}

impl Services {
    pub(super) fn read(db: &Database) -> AppResult<Self> {
        let ids = track_services::enabled_ids(db)?;
        Ok(Self {
            ids: ids.unwrap_or_else(|| Self::default().ids),
            custom: track_services::load_custom(db)?,
        })
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == id)
    }

    /// Name and search page of those ticked: the catalog's, then mine.
    pub fn enabled(&self) -> impl Iterator<Item = (&str, &str)> {
        let catalog = CATALOG.iter().map(|s| (s.id, s.name, s.address));
        let mine = self.custom.iter().map(|s| (&*s.id, &*s.name, &*s.template));
        let all = catalog.chain(mine);
        all.filter(|(id, ..)| self.is_on(id))
            .map(|(_, name, address)| (name, address))
    }

    /// Whether those of the catalog are the ones of a fresh install.
    pub fn is_default(&self) -> bool {
        let catalog = self.ids.iter().filter(|id| !is_custom(id)).count();
        catalog == DEFAULT.len() && DEFAULT.iter().all(|id| self.is_on(id))
    }

    fn toggle(&mut self, id: &str) {
        if self.is_on(id) {
            self.ids.retain(|i| i != id);
        } else {
            self.ids.push(id.to_owned());
        }
    }

    /// The catalog's default ones; mine stay as they are.
    fn reset(&mut self) {
        self.ids.retain(|id| is_custom(id));
        self.ids.splice(0..0, DEFAULT.map(String::from));
    }
}

fn is_custom(id: &str) -> bool {
    id.starts_with("custom:")
}

/// A new ID for one of mine.
fn new_id() -> String {
    // Its keys are random.
    let random = RandomState::new().build_hasher().finish();
    format!("custom:{:08x}", random as u32)
}

impl Player {
    /// Changes the sites ticked: shown at once, and taken back if they cannot be saved.
    fn change_services(self: &Arc<Self>, change: impl FnOnce(&mut Services)) {
        let mut before = Vec::new();
        self.view.send_modify(|v| {
            before.clone_from(&v.prefs.services.ids);
            change(&mut v.prefs.services);
        });
        self.run(move |player| {
            // What is shown by now: of two quick changes, the last one is kept.
            let ids = player.view.borrow().prefs.services.ids.clone();
            let saved = track_services::save_enabled_ids(player.app.db(), ids);
            if saved.is_err() {
                player.view.send_modify(|v| v.prefs.services.ids = before);
            }
            saved
        });
    }

    pub fn toggle_service(self: &Arc<Self>, id: &str) {
        self.change_services(|services| services.toggle(id));
    }

    pub fn reset_services(self: &Arc<Self>) {
        self.change_services(Services::reset);
    }

    /// Saves these sites, and shows them.
    fn save_services(&self, services: Services) -> AppResult<()> {
        let custom = track_services::validate_all(services.custom)?;
        track_services::save_custom(self.app.db(), &custom)?;
        track_services::save_enabled_ids(self.app.db(), services.ids.clone())?;
        self.view.send_modify(|v| {
            v.prefs.services = Services {
                custom,
                ids: services.ids,
            };
        });
        Ok(())
    }

    /// Adds one of mine, ticked.
    pub async fn add_service(
        self: &Arc<Self>,
        name: String,
        template: String,
    ) -> Result<(), String> {
        let player = self.clone();
        done(state::blocking(move || {
            let mut services = player.view.borrow().prefs.services.clone();
            let id = new_id();
            services.ids.push(id.clone());
            services.custom.push(CustomService { id, name, template });
            player.save_services(services)
        }))
        .await
    }

    pub fn remove_service(self: &Arc<Self>, id: String) {
        self.run(move |player| {
            let mut services = player.view.borrow().prefs.services.clone();
            services.ids.retain(|i| *i != id);
            services.custom.retain(|s| s.id != id);
            player.save_services(services)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_are_those_of_the_svelte_app() {
        let svelte = include_str!("../../../src/lib/trackLinks.ts");
        assert_eq!(svelte.matches("=> `https://").count(), CATALOG.len());
        for Site {
            id, name, address, ..
        } in CATALOG
        {
            let address = address.replace("{query}", "${q(t)}");
            let order = [
                format!("id: '{id}'"),
                format!("name: '{name}'"),
                format!("`{address}`"),
            ];
            let from = svelte.find(&order[0]).unwrap_or_else(|| panic!("{id}"));
            let entry = &svelte[from..];
            let entry = &entry[..entry.find("},").unwrap()];
            assert!(order.iter().all(|part| entry.contains(part)), "{id}");
        }
    }

    #[test]
    fn a_track_is_searched_whatever_its_characters() {
        let found = address("https://a.org/?q={query}&t=1", "AC/DC – T.N.T. (live)!");
        assert_eq!(
            found,
            "https://a.org/?q=AC%2FDC%20%E2%80%93%20T.N.T.%20(live)!&t=1"
        );
    }

    fn names(services: &Services) -> Vec<&str> {
        services.enabled().map(|(name, _)| name).collect()
    }

    #[test]
    fn the_menu_lists_the_sites_chosen_in_the_order_of_the_catalog() {
        let mut services = Services::default();
        let fresh = [
            "YouTube",
            "YouTube Music",
            "Spotify",
            "Deezer",
            "Apple Music",
            "Bandcamp",
            "Discogs",
        ];
        assert_eq!(names(&services), fresh);
        assert!(services.is_default());
        for id in ["youtube", "youtube-music", "spotify", "deezer", "bandcamp"] {
            services.toggle(id);
        }
        services.toggle("qobuz");
        assert_eq!(names(&services), ["Apple Music", "Qobuz", "Discogs"]);
        assert!(!services.is_default() && services.is_on("qobuz"));
    }

    #[test]
    fn the_default_list_leaves_my_sites_as_they_are() {
        let mut services = Services::default();
        let site = |id: &str| CustomService {
            id: id.into(),
            name: id.into(),
            template: "https://a.org/{query}".into(),
        };
        services.custom = vec![site("custom:1"), site("custom:2")];
        services.toggle("custom:2");
        // Mine have no say in it.
        assert!(services.is_default());
        services.toggle("youtube");
        services.reset();
        assert!(services.is_default() && services.is_on("custom:2"));
        assert_eq!(names(&services).last(), Some(&"custom:2"));
        // Gone from the list, still ticked in the settings of an older version.
        services.custom.clear();
        assert_eq!(names(&services).len(), 7);
    }

    #[test]
    fn what_is_wrong_with_a_site_is_said() {
        let said = |name, address| problem(name, address).unwrap_or("fine");
        let ok = "https://yewtu.be/search?q={query}";
        assert_eq!(said(" Invidious ", ok), "fine");
        assert_eq!(said(" ", ok), "Give the site a name");
        let long = "a".repeat(41);
        assert_eq!(
            problem(&long, ok),
            Some("The name must be at most 40 characters")
        );
        let https = "The address must start with https://";
        assert_eq!(said("x", "http://yewtu.be/{query}"), https);
        let once = "Put {query} once where the search goes";
        assert_eq!(said("x", "https://yewtu.be/"), once);
        assert_eq!(said("x", "https://yewtu.be/{query}{query}"), once);
        let host = "The address needs a site name, without login";
        assert_eq!(said("x", "https:///{query}"), host);
        assert_eq!(said("x", "https://me@yewtu.be/{query}"), host);
        assert_eq!(
            said("x", "https://a b/{query}"),
            "This address is not valid"
        );
    }
}
