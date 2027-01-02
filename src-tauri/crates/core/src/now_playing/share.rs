// SPDX-License-Identifier: MPL-2.0
//! The station sheet's recipe tools: the local file to edit, and the recipe ready to share.

use std::path::PathBuf;
use std::sync::Arc;

use soundfolk_nowplaying::Timestamp;

use super::WebTitles;
use crate::audio::StationRef;
use crate::error::AppResult;
use crate::recipes::{self, EditedStation, PreparedShare};
use crate::state::blocking;

impl WebTitles {
    /// The station's recipe as a local file, to open in the user's editor (see
    /// [`recipes::file_to_edit`]). Reads and writes files: never on the async runtime.
    pub fn file_to_edit(
        &self,
        station: &StationRef,
        stream: &str,
        name: Option<&str>,
        homepage: Option<&str>,
    ) -> AppResult<PathBuf> {
        let broken = self.local_error_for(station, stream);
        recipes::file_to_edit(
            self.recipes(),
            EditedStation {
                id: station.id.as_deref(),
                stream,
                name,
                homepage,
                broken: broken.map(|e| e.path.into()),
            },
        )
    }

    /// Prepares the station's local recipe for the shared list: reads the page now, keeps the
    /// excerpt the recipe reads as its fixture, writes the `[[test]]`, and fills in the "Share a
    /// recipe" issue form. A bot turns the issue into a pull request. Returns the recipe's id too.
    pub async fn prepare_share(
        self: &Arc<Self>,
        station: &StationRef,
        stream: &str,
    ) -> AppResult<(String, PreparedShare)> {
        let (web, id, stream) = (self.clone(), station.id.clone(), stream.to_owned());
        let (entry, text) = blocking(move || {
            web.reload_recipes();
            recipes::local_recipe(web.recipes(), id.as_deref(), &stream)
        })
        .await?;
        let Some((page, _)) = entry.recipe.page() else {
            return Err(format!(
                "This recipe reads no page, so there is no excerpt to send with it. Propose it on {}.",
                recipes::REPOSITORY
            )
            .into());
        };
        let page_url = page.url.clone();
        let (page, date) = self
            .read_page(&page_url)
            .await
            .map_err(|e| format!("Could not read the page: {e}."))?;
        let at = date.unwrap_or_else(Timestamp::now);
        let recipes = self.recipes().clone();
        blocking(move || {
            let prepared = recipes::prepare_share(&recipes, &entry, &text, &page_url, &page, at)?;
            Ok((entry.id, prepared))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::{template, Recipes, Template};

    const STREAM: &str = "https://example.org/live";

    fn web(name: &str) -> (Arc<WebTitles>, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("soundfolk-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let recipes = Arc::new(Recipes::new(Some(dir.clone())));
        (
            Arc::new(WebTitles::new(recipes, true, Box::new(|_| {}))),
            dir,
        )
    }

    fn recipe(page: &str) -> String {
        template(&Template {
            name: "My radio",
            station_id: None,
            stream: STREAM,
            homepage: Some(page),
        })
        .replace("item = \"\"", "item = \"li\"")
        .replace("artist = \"\"", "artist = \".a\"")
        .replace("title = \"\"", "title = \".t\"")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_local_recipe_is_shared_with_what_it_reads() {
        let (web, dir) = web("ok");
        let html = "<html><body><ul><li><b class=\"a\">Air</b><i class=\"t\">Sexy Boy</i></li></ul></body></html>";
        let page = crate::http::serve(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}",
                html.len()
            )
            .into_bytes(),
        )
        .await;
        // Saved since the last look at the folder.
        std::fs::write(dir.join("my-radio.toml"), recipe(&page)).unwrap();
        let (id, prepared) = web
            .prepare_share(&StationRef::default(), STREAM)
            .await
            .unwrap();
        assert_eq!(id, "my-radio");
        assert!(prepared.link.contains("recipe-id=my-radio"));
        assert!(prepared.link.contains("Sexy"), "{}", prepared.link);
        assert!(prepared.folder.join("stations/my-radio.toml").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_cannot_be_shared_says_why() {
        let (web, dir) = web("no");
        let station = StationRef::default();
        let why = |outcome: AppResult<_>| outcome.map(|_| ()).unwrap_err().to_string();
        let none = why(web.prepare_share(&station, STREAM).await);
        assert!(none.contains("No recipe"), "{none}");
        // Shipped with the app: not the listener's.
        let shipped = web.prepare_share(&station, "https://live.aurafm.org/Frequence7");
        let shipped = why(shipped.await);
        assert!(shipped.contains("Only your own"), "{shipped}");
        std::fs::write(
            dir.join("jingles.toml"),
            "schema = 3\nname = \"Jingles\"\nmatch = { streams = [\"example.org/live\"] }\n\
             ignore = [\"^Jingle$\"]\n",
        )
        .unwrap();
        let no_page = why(web.prepare_share(&station, STREAM).await);
        assert!(no_page.contains("reads no page"), "{no_page}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_file_to_edit_is_the_one_that_does_not_load() {
        let (web, dir) = web("edit");
        let edited = |web: &WebTitles| {
            web.file_to_edit(&StationRef::default(), STREAM, Some("My radio"), None)
                .unwrap()
        };
        let new = edited(&web);
        assert_eq!(new, dir.join("my-radio.toml"));
        std::fs::write(
            dir.join("broken.toml"),
            "schema = 1\nmatch = { streams = [\"example.org/live\"] }\n",
        )
        .unwrap();
        std::fs::remove_file(new).unwrap();
        web.reload_recipes();
        assert_eq!(edited(&web), dir.join("broken.toml"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
