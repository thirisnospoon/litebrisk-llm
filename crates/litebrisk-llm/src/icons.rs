//! SVG icons built into the binary: Lucide (ISC) and a few of our own;
//! `assets/icons/LICENSE-lucide.txt` says which is which. GPUI draws them as masks, so one
//! file serves every color.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, SharedString, Styled, Svg, px, svg};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/", $name, ".svg")),
        )),*];
    };
}

icons![
    "arrow-down",
    "arrow-left",
    "arrow-up",
    "box",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "compass",
    "copy",
    "download",
    "ellipsis",
    "external-link",
    "file-text",
    "folder",
    "folder-plus",
    "gauge",
    "lightbulb",
    "message-square",
    "paperclip",
    "pencil",
    "pin",
    "plus",
    "rotate-ccw",
    "scroll-text",
    "search",
    "settings-2",
    "star",
    "star-solid",
    "stop-solid",
    "trash-2",
    "triangle-alert",
    "x",
];

/// The embedded icons as GPUI assets (`icons/<name>.svg`).
#[derive(Debug)]
pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// An icon `size` px square, in `color`.
pub(crate) fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_an_svg_and_loads_by_its_path() {
        for (path, bytes) in ICONS {
            assert!(bytes.starts_with(b"<svg"), "{path}");
            assert!(Assets.load(path).unwrap().is_some());
        }
        assert!(Assets.load("icons/none.svg").unwrap().is_none());
    }
}
