//! Colors and fonts. The palette is Brisk IDE's, so the products of the family look alike;
//! status colors are adapted from it where Brisk's would not read on these backgrounds.
//! Text colors keep 4.5:1 contrast against the backgrounds they are used on.

use gpui::{Hsla, WindowAppearance, rgb};
use store::Appearance;

pub(crate) const UI_FONT: &str = "Segoe UI";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) is_dark: bool,
    /// The window behind the panels: a little darker than everything on it.
    pub(crate) frame: Hsla,
    /// The panels and the content in them.
    pub(crate) bg: Hsla,
    /// Raised surfaces on a panel: your messages, code, menus.
    pub(crate) panel: Hsla,
    pub(crate) divider: Hsla,
    pub(crate) text: Hsla,
    pub(crate) text_muted: Hsla,
    pub(crate) hover: Hsla,
    pub(crate) press: Hsla,
    /// The current item in a list or navigation.
    pub(crate) selected: Hsla,
    pub(crate) focus_ring: Hsla,
    /// The fill of a primary or selected control, and the text on it.
    pub(crate) fill: Hsla,
    pub(crate) on_fill: Hsla,
    pub(crate) ok: Hsla,
    pub(crate) warning: Hsla,
    pub(crate) warning_bg: Hsla,
    pub(crate) error: Hsla,
    pub(crate) error_bg: Hsla,
    /// Behind the words found in a chat, and behind the match that is the current one.
    pub(crate) mark: Hsla,
    pub(crate) mark_current: Hsla,
    /// Code in replies, on `panel`.
    pub(crate) code_keyword: Hsla,
    pub(crate) code_string: Hsla,
    pub(crate) code_comment: Hsla,
    pub(crate) code_number: Hsla,
}

impl Theme {
    pub(crate) fn light() -> Self {
        Self {
            is_dark: false,
            frame: rgb(0xe9ebef).into(),
            bg: rgb(0xffffff).into(),
            panel: rgb(0xf7f8fa).into(),
            divider: rgb(0xdfe1e5).into(),
            text: rgb(0x1e1f22).into(),
            text_muted: rgb(0x5e6370).into(),
            hover: rgb(0xe6e8ed).into(),
            press: rgb(0xd3d5db).into(),
            selected: rgb(0xd5e1ff).into(),
            focus_ring: rgb(0x3574f0).into(),
            fill: rgb(0x315fbd).into(),
            on_fill: rgb(0xffffff).into(),
            // Brisk's 0x369650, darkened to read on white.
            ok: rgb(0x2b7a3e).into(),
            warning: rgb(0x8f5e00).into(),
            warning_bg: rgb(0xfff4d6).into(),
            error: rgb(0xc62828).into(),
            error_bg: rgb(0xfde8e8).into(),
            mark: rgb(0xffe9a3).into(),
            mark_current: rgb(0xffbf5e).into(),
            code_keyword: rgb(0x0033b3).into(),
            code_string: rgb(0x067d17).into(),
            code_comment: rgb(0x6b6f78).into(),
            code_number: rgb(0x1750eb).into(),
        }
    }

    pub(crate) fn dark() -> Self {
        Self {
            is_dark: true,
            frame: rgb(0x131416).into(),
            bg: rgb(0x1e1f22).into(),
            panel: rgb(0x2b2d30).into(),
            divider: rgb(0x393b40).into(),
            text: rgb(0xdfe1e5).into(),
            // Brisk uses 0x8c8f96, which is 4.3:1 on the panel.
            text_muted: rgb(0x989ba2).into(),
            hover: rgb(0x35373b).into(),
            press: rgb(0x43454a).into(),
            selected: rgb(0x2e436e).into(),
            focus_ring: rgb(0x3574f0).into(),
            fill: rgb(0x3369d6).into(),
            on_fill: rgb(0xffffff).into(),
            ok: rgb(0x5fb865).into(),
            warning: rgb(0xe0b84a).into(),
            warning_bg: rgb(0x3d3423).into(),
            error: rgb(0xf75464).into(),
            error_bg: rgb(0x392123).into(),
            mark: rgb(0x55471a).into(),
            mark_current: rgb(0x805300).into(),
            code_keyword: rgb(0xcf8e6d).into(),
            code_string: rgb(0x6aab73).into(),
            code_comment: rgb(0x989ba2).into(),
            code_number: rgb(0x2aacb8).into(),
        }
    }

    pub(crate) fn for_window(appearance: Appearance, system: WindowAppearance) -> Self {
        if is_dark(appearance, system) {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

fn is_dark(appearance: Appearance, system: WindowAppearance) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => matches!(
            system,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_follows_windows_and_a_choice_overrides_it() {
        for system in [WindowAppearance::Light, WindowAppearance::VibrantLight] {
            assert!(!is_dark(Appearance::System, system));
            assert!(is_dark(Appearance::Dark, system));
        }
        for system in [WindowAppearance::Dark, WindowAppearance::VibrantDark] {
            assert!(is_dark(Appearance::System, system));
            assert!(!is_dark(Appearance::Light, system));
        }
    }

    /// WCAG relative luminance contrast of two colors.
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        fn luminance(c: Hsla) -> f32 {
            let c = c.to_rgb();
            let channel = |v: f32| {
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
        }
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_is_readable_on_the_backgrounds_it_is_used_on() {
        for t in [Theme::light(), Theme::dark()] {
            for (fg, bg) in [
                (t.text, t.bg),
                (t.text, t.panel),
                (t.text, t.frame),
                (t.text_muted, t.frame),
                (t.text, t.selected),
                (t.text, t.mark),
                (t.text, t.mark_current),
                (t.text_muted, t.bg),
                (t.text_muted, t.panel),
                (t.on_fill, t.fill),
                (t.ok, t.bg),
                (t.warning, t.bg),
                (t.error, t.bg),
                (t.warning, t.warning_bg),
                (t.error, t.error_bg),
            ] {
                assert!(
                    contrast(fg, bg) >= 4.5,
                    "{fg:?} on {bg:?}: {}",
                    contrast(fg, bg)
                );
            }
        }
    }
}
