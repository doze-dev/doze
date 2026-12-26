//! Embedded icons, fonts and the menu-bar pictures. The icons are the paths the React app draws inline (titlebar.tsx,
//! bell.tsx); GPUI paints an SVG as a mask in the text colour. The fonts are Geist and Geist Mono 1.9.2
//! (OFL-1.1), cut from the variable fonts into static weights and subset (assets/fonts/README.md): GPUI loads a
//! variable font from memory at its default instance only, so each weight the type table names is its own face.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

const HOME: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 7.2 8 2.5l5.5 4.7"/><path d="M4 6.2v7h3v-3.6h2v3.6h3v-7"/></svg>"#;
/// The Containers tab's mark: a box, its lid and its seam.
const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5 8 2.5 13.5 5v6L8 13.5 2.5 11z"/><path d="M2.5 5 8 7.5 13.5 5M8 7.5v6"/></svg>"#;
const BELL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/></svg>"#;
const SEARCH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>"#;
const CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="round"><path d="M4 4l8 8M12 4l-8 8"/></svg>"#;
const STAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"><path d="m8 1.9 1.9 3.8 4.2.6-3 3 .7 4.2L8 11.5l-3.8 2 .7-4.2-3-3 4.2-.6z"/></svg>"#;
const MINIMAP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"><rect x="1.5" y="2.5" width="13" height="11" rx="2"/><rect x="8" y="8" width="5" height="4" rx="1" fill="white"/></svg>"#;
const DOTS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="3.5" cy="8" r="1.4" fill="white"/><circle cx="8" cy="8" r="1.4" fill="white"/><circle cx="12.5" cy="8" r="1.4" fill="white"/></svg>"#;
/// The Grid tooltip's arrow.
const CARET: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 6"><path d="M0 6 6 0 12 6z" fill="white"/></svg>"#;
/// A folder's chevron, pointing right (turned a quarter when open).
const CHEVRON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.5 10.5 8 6 12.5"/></svg>"#;
/// The copy glyph (`⧉` in the React page, drawn so it sits on the text's middle).
const COPY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4"><rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h.5"/></svg>"#;
/// The pin (overview.tsx `PinGlyph`).
const PIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M6 1.5h4l-.8 4.2L12 8.5V10H8.6V15H7.4V10H4V8.5l2.8-2.8z" fill="white"/></svg>"#;
/// A tick (the start sheet's boxes).
const CHECK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5 6.5 11.5 12.5 4.5"/></svg>"#;
/// A crescent moon: Sleep everything.
const MOON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5" stroke-linejoin="round"><path d="M13.2 9.6A5.6 5.6 0 0 1 6.4 2.8a5.6 5.6 0 1 0 6.8 6.8z"/></svg>"#;
/// A sun: Wake all, the way back from Sleep everything.
const SUN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5" stroke-linecap="round"><circle cx="8" cy="8" r="2.9"/><path d="M8 1.4v1.5M8 13.1v1.5M1.4 8h1.5M13.1 8h1.5M3.3 3.3l1.1 1.1M11.6 11.6l1.1 1.1M3.3 12.7l1.1-1.1M11.6 4.4l1.1-1.1"/></svg>"#;
/// A quarter of a ring, turned by `widgets::spinner`: an action under way.
const SPIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="2" stroke-linecap="round"><circle cx="8" cy="8" r="6" stroke-opacity="0.25"/><path d="M8 2a6 6 0 0 1 6 6"/></svg>"#;
/// Two rings that overlap: a container several stacks share.
const SHARED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.5"><circle cx="6" cy="8" r="3.6"/><circle cx="10" cy="8" r="3.6"/></svg>"#;
/// A folder (the Files tab's rows).
const FOLDER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"><path d="M1.75 4.25a1 1 0 0 1 1-1h3.4l1.5 1.6h5.6a1 1 0 0 1 1 1v6.9a1 1 0 0 1-1 1H2.75a1 1 0 0 1-1-1z"/></svg>"#;
/// A file, its corner folded (the Files tab's rows).
const FILE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"><path d="M3.5 2.25a.75.75 0 0 1 .75-.75H9.5l3 3v9.25a.75.75 0 0 1-.75.75h-7.5a.75.75 0 0 1-.75-.75z"/><path d="M9.5 1.5v3h3"/></svg>"#;
/// The doze mark, whole (website/brand/doze.svg): the Library's head draws it in its own colours.
const BRAND: &str = include_str!("../assets/brand/doze.svg");

/// The mark as the window draws it: at most 32 px (64 device pixels on a 2× display). gpui decodes an `img` at the
/// file's own size and keeps the pixels for the life of the app, so the file's 512 px (it is the app icon's source too)
/// would hold megabytes for a 32 px mark; at 64 it is 16 KB.
fn brand() -> String {
    BRAND.replacen(
        r#"width="512" height="512""#,
        r#"width="64" height="64""#,
        1,
    )
}

/// Three bars `gap` apart, as density.tsx draws them.
fn lines(gap: f32) -> String {
    let top = 8.0 - gap;
    let bars: String = (0..3)
        .map(|i| {
            format!(
                r#"<rect x="2" y="{}" width="12" height="1.5" rx="0.75" fill="white"/>"#,
                top + i as f32 * gap - 0.75
            )
        })
        .collect();
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">{bars}</svg>"#)
}

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let svg: Cow<'static, str> = match path {
            "icons/close.svg" => CLOSE.into(),
            "icons/minimap.svg" => MINIMAP.into(),
            "icons/star.svg" => STAR.into(),
            "icons/star-on.svg" => STAR.replace(r#"fill="none""#, r#"fill="white""#).into(),
            "icons/home.svg" => HOME.into(),
            "icons/box.svg" => BOX.into(),
            "icons/bell.svg" => BELL.into(),
            "icons/search.svg" => SEARCH.into(),
            "icons/dots.svg" => DOTS.into(),
            "icons/lines-3.svg" => lines(3.0).into(),
            "icons/lines-4.5.svg" => lines(4.5).into(),
            "icons/lines-6.svg" => lines(6.0).into(),
            "icons/copy.svg" => COPY.into(),
            "icons/caret.svg" => CARET.into(),
            "icons/chevron.svg" => CHEVRON.into(),
            "icons/pin.svg" => PIN.into(),
            "icons/check.svg" => CHECK.into(),
            "icons/moon.svg" => MOON.into(),
            "icons/sun.svg" => SUN.into(),
            "icons/spin.svg" => SPIN.into(),
            "icons/shared.svg" => SHARED.into(),
            "icons/folder.svg" => FOLDER.into(),
            "icons/file.svg" => FILE.into(),
            "brand/doze.svg" => brand().into(),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Owned(svg.into_owned().into_bytes())))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// The faces: family "Geist" at 400, 500, 600, 650, 700 and 750, and "Geist Mono" at 400 to 700 (ty.rs names them).
pub(crate) const FONTS: [&[u8]; 10] = [
    include_bytes!("../assets/fonts/Geist-400.ttf"),
    include_bytes!("../assets/fonts/Geist-500.ttf"),
    include_bytes!("../assets/fonts/Geist-600.ttf"),
    include_bytes!("../assets/fonts/Geist-650.ttf"),
    include_bytes!("../assets/fonts/Geist-700.ttf"),
    include_bytes!("../assets/fonts/Geist-750.ttf"),
    include_bytes!("../assets/fonts/GeistMono-400.ttf"),
    include_bytes!("../assets/fonts/GeistMono-500.ttf"),
    include_bytes!("../assets/fonts/GeistMono-600.ttf"),
    include_bytes!("../assets/fonts/GeistMono-700.ttf"),
];

/// The menu-bar item's template images: the brand bat cropped to its outline, 20 pt tall in the 22 pt menu
/// bar (Apple suggests 18; at 18 the bat read too small), drawn at 1x and 2x by `tools/tray-icons`.
pub(crate) const TRAY: doze_os::ui::Icons = doze_os::ui::Icons {
    calm: doze_os::ui::Icon {
        x1: include_bytes!("../assets/tray/bat-1x.png"),
        x2: include_bytes!("../assets/tray/bat-2x.png"),
    },
    alert: doze_os::ui::Icon {
        x1: include_bytes!("../assets/tray/bat-alert-1x.png"),
        x2: include_bytes!("../assets/tray/bat-alert-2x.png"),
    },
};

#[cfg(test)]
mod tests {
    /// A PNG's width and height, from its header.
    fn size(png: &[u8]) -> (u32, u32) {
        assert_eq!(png.get(..8), Some(&b"\x89PNG\r\n\x1a\n"[..]), "a PNG");
        let n = |at: usize| {
            png.get(at..at + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_be_bytes)
        };
        (n(16).unwrap_or(0), n(20).unwrap_or(0))
    }

    #[test]
    fn the_bar_icons_are_20_points_tall_pixel_exact_at_each_scale_and_the_same_frame() {
        let t = super::TRAY;
        let (w, h) = size(t.calm.x1);
        assert_eq!(h, 20, "the bat's height in the 22 pt bar");
        assert!(
            (8..=16).contains(&w),
            "as wide as the bat, not a padded square: {w}"
        );
        assert_eq!(size(t.calm.x2), (2 * w, 40), "2x drawn at twice the pixels");
        // The alert picture shares the frame, so the item keeps its width and the bat its place when it turns.
        assert_eq!(size(t.alert.x1), (w, h));
        assert_eq!(size(t.alert.x2), (2 * w, 40));
    }

    #[test]
    fn the_mark_is_served_at_the_size_it_is_drawn() {
        let svg = super::brand();
        assert!(
            svg.contains(r#"width="64" height="64""#),
            "the file's size changed: update `brand`"
        );
    }
}
