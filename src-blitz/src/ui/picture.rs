// SPDX-License-Identifier: MPL-2.0
//! The picture of the player: the cover, the station's logo, or the waves without either. The core
//! downloads it. The page is given the decoded image rather than its address: Blitz keeps every
//! image it loads from an address, as big as it came, until the window closes.

use std::rc::Rc;
use std::sync::Arc;

use blitz_dom::node::{ImageData, RasterImageData, SpecialElementData};
use blitz_dom::{BaseDocument, DocumentConfig, LocalName, NodeId, QualName, local_name, ns};
use blitz_shell::DataUriNetProvider;
use dioxus_native::prelude::*;
use soundfolk_core::state;

use super::Abort;
use super::keys::on_node;
use crate::icons::waves;
use crate::player::{Art, View, player};

/// An image half as wide and half as high, in RGBA.
fn halved(width: u32, height: u32, pixels: &[u8]) -> (u32, u32, Vec<u8>) {
    let (w, h) = (width / 2, height / 2);
    let at = |x: u32, y: u32| {
        let start = (y as usize * width as usize + x as usize) * 4;
        &pixels[start..start + 4]
    };
    let mut half = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (x * 2, y * 2);
            let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            let alpha: u32 = four.iter().map(|p| u32::from(p[3])).sum();
            for channel in 0..3 {
                // What cannot be seen has no say in the color.
                let sum: u32 = four
                    .iter()
                    .map(|p| u32::from(p[channel]) * u32::from(p[3]))
                    .sum();
                half.push((sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8);
            }
            half.push(((alpha + 2) / 4) as u8);
        }
    }
    (w, h, half)
}

/// An image whose short side is not twice what is `enough`: its size, and its pixels.
fn reduced(
    mut width: u32,
    mut height: u32,
    mut pixels: Vec<u8>,
    enough: u32,
) -> ((u32, u32), Vec<u8>) {
    while width.min(height) >= 2 * enough {
        (width, height, pixels) = halved(width, height, &pixels);
    }
    ((width, height), pixels)
}

/// The image of a `data:` address. `None` for what Blitz does not draw (ICO, BMP).
fn read(address: &str, enough: u32) -> Option<ImageData> {
    // A page of its own, dropped with all it keeps.
    let mut page = BaseDocument::new(DocumentConfig {
        net_provider: Some(DataUriNetProvider::shared(None)),
        ..Default::default()
    });
    let root = page.root_node().id;
    let mut change = page.mutate();
    let image = change.create_element(QualName::new(None, ns!(html), local_name!("img")), vec![]);
    change.append_children(root, &[image]);
    change.set_attribute(
        image,
        QualName::new(None, ns!(), local_name!("src")),
        address,
    );
    drop(change);
    page.handle_messages();
    let element = page.get_node_mut(image)?.element_data_mut()?;
    match std::mem::replace(&mut element.special_data, SpecialElementData::None) {
        SpecialElementData::Image(image) => match *image {
            ImageData::Raster(image) if image.width.min(image.height) >= 2 * enough => {
                let pixels = image.data.data().to_vec();
                let ((width, height), pixels) = reduced(image.width, image.height, pixels, enough);
                let image = RasterImageData::new(width, height, Arc::new(pixels));
                Some(ImageData::Raster(image))
            }
            ImageData::None => None,
            image => Some(image),
        },
        _ => None,
    }
}

async fn load(url: Arc<str>, enough: u32) -> Result<ImageData, String> {
    let address = player().inline(&url).await?;
    let image = state::spawn_blocking(move || read(&address, enough)).await;
    image
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "not an image that can be drawn".into())
}

/// Gives an `<img>` without an address its image.
fn put(doc: &mut BaseDocument, node: NodeId, image: ImageData) {
    let Some(element) = doc
        .get_node_mut(node)
        .and_then(|node| node.element_data_mut())
    else {
        return;
    };
    element.special_data = SpecialElementData::Image(Box::new(image));
    // Any change of the page: it is drawn again.
    let drawn = QualName::new(None, ns!(), LocalName::from("data-drawn"));
    doc.mutate().set_attribute(node, drawn, "true");
}

/// An image ready to be drawn.
#[derive(Clone)]
struct Shown {
    image: Rc<ImageData>,
    logo: bool,
    /// Which one it is: each has its own element.
    turn: u32,
}

/// `enough`: the pixels its short side needs, on a screen at twice the density.
#[component]
pub fn Picture(class: &'static str, enough: u32, view: Signal<View>) -> Element {
    let told = use_memo(move || view.read().art());
    let mut shown = use_signal(|| None::<Shown>);
    let mut wanted = use_hook(|| CopyValue::new(None::<Art>));
    let mut loading = use_hook(|| CopyValue::new(None::<dioxus_vdom::Task>));
    let mut turn = use_hook(|| CopyValue::new(0));
    use_effect(move || {
        // Between a title and its picture, the one before stays.
        let Some(art) = told() else { return };
        if *wanted.peek() == art {
            return;
        }
        wanted.set(art.clone());
        if let Some(task) = loading.take() {
            task.cancel();
        }
        let Some(Art { url, logo }) = art else {
            shown.set(None);
            return;
        };
        loading.set(Some(spawn(async move {
            let mut read = Abort(state::spawn(load(url, enough)));
            let read = (&mut read.0).await;
            let image = read.unwrap_or_else(|e| Err(e.to_string()));
            turn += 1;
            shown.set(match image {
                Ok(image) => Some(Shown {
                    image: Rc::new(image),
                    logo,
                    turn: turn(),
                }),
                Err(e) => {
                    tracing::debug!("picture not shown: {e}");
                    None
                }
            });
        })));
    });
    let Some(Shown { image, logo, turn }) = shown() else {
        return rsx! {
            div { class: "{class} art", dangerous_inner_html: waves() }
        };
    };
    rsx! {
        div { class,
            for turn in [turn] {
                img {
                    key: "{turn}",
                    class: "PlayerControls-cover",
                    "data-logo": "{logo}",
                    alt: "",
                    onmounted: {
                        let image = image.clone();
                        move |e: MountedEvent| {
                            let image = (*image).clone();
                            on_node(Some(e.data()), |doc, node| put(doc, node, image));
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use blitz_dom::node::ImageData;

    use super::*;

    const DOT: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn an_image_is_read_from_its_address() {
        let Some(ImageData::Raster(dot)) = read(DOT, 224) else {
            panic!("not read");
        };
        assert_eq!((dot.width, dot.height), (1, 1));
        // `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>`
        let svg = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxIDEiLz4=";
        assert!(matches!(read(svg, 224), Some(ImageData::Svg(_))));
    }

    #[test]
    fn what_is_not_an_image_is_not_shown() {
        for address in ["data:image/png;base64,AAAA", "data:image/png;base64,", "x"] {
            assert!(read(address, 224).is_none(), "{address}");
        }
    }

    #[test]
    fn a_big_image_is_halved_until_it_fits_the_tile() {
        // Two columns: black, then white.
        let pixels = [[0, 0, 0, 255], [255, 255, 255, 255]].concat().repeat(2);
        assert_eq!(halved(2, 2, &pixels), (1, 1, vec![128, 128, 128, 255]));
        // The odd column and row at the end are left out.
        assert_eq!(halved(3, 3, &[7; 36]), (1, 1, vec![7; 4]));
        assert_eq!(
            reduced(900, 1800, vec![7; 900 * 1800 * 4], 224).0,
            (225, 450)
        );
        assert_eq!(
            reduced(447, 2000, vec![7; 447 * 2000 * 4], 224).0,
            (447, 2000)
        );
    }
}
