//! The icons as the protocol carries them: squares of pixels, alpha first. The app's pictures are templates (black on
//! clear, tinted by macOS to its bar). No Linux tray tints, and none says whether its panel is dark or light, so the bat
//! is painted in the brand's amber, which reads on both.

use std::io;

use zbus::zvariant::{Array, Type, Value};

use super::super::{Icon, Icons, TrayIcon};

/// `#F0A24B`, the amber of the brand's tile (apps/doze-app/assets/brand/doze.svg).
const AMBER: [u8; 3] = [0xF0, 0xA2, 0x4B];

/// One size of an icon: `side` × `side` pixels, each alpha, red, green, blue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pixmap {
    pub(super) side: u32,
    pub(super) argb: Vec<u8>,
}

/// Both icons, each at 1x and 2x.
#[derive(Debug)]
pub(super) struct Pictures {
    calm: [Pixmap; 2],
    alert: [Pixmap; 2],
}

impl Pictures {
    pub(super) fn load(icons: &Icons) -> io::Result<Pictures> {
        let both = |i: &Icon| Ok::<_, io::Error>([pixmap(i.x1, 1)?, pixmap(i.x2, 2)?]);
        Ok(Pictures {
            calm: both(&icons.calm)?,
            alert: both(&icons.alert)?,
        })
    }

    pub(super) fn of(&self, icon: TrayIcon) -> &[Pixmap] {
        match icon {
            TrayIcon::Calm => &self.calm,
            TrayIcon::Alert => &self.alert,
        }
    }

    /// The icon's side at 1x.
    pub(super) fn side(&self) -> Option<u32> {
        self.calm.first().map(|p| p.side)
    }
}

/// `a(iiay)`: the pixmaps as the protocol's array.
pub(super) fn array(pixmaps: &[Pixmap]) -> Array<'static> {
    let mut out = Array::new(<(i32, i32, Vec<u8>)>::SIGNATURE);
    for p in pixmaps {
        let side = i32::try_from(p.side).unwrap_or(0);
        let _ = out.append(Value::from((side, side, p.argb.clone())));
    }
    out
}

/// A template PNG, centred in a square with a pixel (at 1x) clear above and below, and painted.
fn pixmap(png: &[u8], scale: u32) -> io::Result<Pixmap> {
    let mut d = png::Decoder::new(io::Cursor::new(png));
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info().map_err(io::Error::other)?;
    let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
    let info = r.next_frame(&mut buf).map_err(io::Error::other)?;
    let (w, h) = (info.width, info.height);
    let channels = info.color_type.samples();
    let side = w.max(h) + 2 * scale;
    let (left, top) = ((side - w) / 2, (side - h) / 2);
    let alphas: Vec<u8> = buf
        .chunks_exact(channels)
        .map(|p| p.last().copied().unwrap_or(0))
        .collect();
    let mut argb = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let a = match (x.checked_sub(left), y.checked_sub(top)) {
                (Some(x), Some(y)) if x < w => {
                    alphas.get((y * w + x) as usize).copied().unwrap_or(0)
                }
                _ => 0,
            };
            argb.push(a);
            argb.extend(AMBER);
        }
    }
    Ok(Pixmap { side, argb })
}
