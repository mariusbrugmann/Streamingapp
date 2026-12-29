//! The logo in the accent colour of Windows: a play sign with the next one behind it, on nothing.
//! The interface has the same shape in `Logo.tsx`, and the same two tones in `palette.ts`.

/// Of the sheet it is drawn on.
const SHEET: f64 = 64.0;
/// The corners before they are rounded, and by how much.
const CORNERS: [(f64, f64); 3] = [(10.5, 8.5), (55.0, 32.0), (10.5, 55.5)];
const ROUND: f64 = 4.0;
/// The gap between both parts at the top of the sheet, and how much it moves left on the way down.
const GAP: (f64, f64) = (26.0, 29.5);
const SLANT: f64 = 12.0 / SHEET;
/// Each pixel is looked at this many times in both directions.
const FINE: u32 = 6;

pub type Rgb = [u8; 3];

/// Reads `#rrggbb`.
pub fn parse(colour: &str) -> Option<Rgb> {
    let digits = colour.strip_prefix('#').filter(|d| d.len() == 6)?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b])
}

/// The part in front and the one behind it.
pub fn tones(accent: Rgb) -> [Rgb; 2] {
    let front = with_lightness(accent, lightness(accent).clamp(0.3, 0.62));
    // Halfway to white.
    [front, front.map(|part| part.div_ceil(2) + 127)]
}

fn lightness(colour: Rgb) -> f64 {
    let (most, least) = ends(colour);
    (most + least) / 2.0
}

fn ends(colour: Rgb) -> (f64, f64) {
    let parts = colour.map(|part| f64::from(part) / 255.0);
    (
        parts.into_iter().fold(0.0, f64::max),
        parts.into_iter().fold(1.0, f64::min),
    )
}

/// The same hue and saturation, lighter or darker.
fn with_lightness(colour: Rgb, wanted: f64) -> Rgb {
    let (most, least) = ends(colour);
    let range = most - least;
    let light = (most + least) / 2.0;
    let saturation = if range > 0.0 {
        range / (1.0 - (2.0 * light - 1.0).abs())
    } else {
        0.0
    };
    let reach = saturation * (1.0 - (2.0 * wanted - 1.0).abs());
    colour.map(|part| {
        let place = if range > 0.0 {
            (f64::from(part) / 255.0 - least) / range
        } else {
            0.5
        };
        ((wanted + (place - 0.5) * reach).clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

/// `size` by `size` pixels of red, green, blue and opacity.
pub fn draw(size: u32, accent: Rgb) -> Vec<u8> {
    let [front, behind] = tones(accent);
    let step = SHEET / f64::from(size * FINE);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (mut sum, mut hits) = ([0u32; 3], 0);
            for n in 0..FINE * FINE {
                let at = |pixel: u32, part: u32| (f64::from(pixel * FINE + part) + 0.5) * step;
                let (px, py) = (at(x, n % FINE), at(y, n / FINE));
                let across = px + py * SLANT;
                if (GAP.0..GAP.1).contains(&across) || !inside(px, py) {
                    continue;
                }
                let colour = if across < GAP.0 { behind } else { front };
                for (total, part) in sum.iter_mut().zip(colour) {
                    *total += u32::from(part);
                }
                hits += 1;
            }
            pixels.extend(sum.map(|total| total.checked_div(hits).unwrap_or(0) as u8));
            pixels.push((hits * 255 / (FINE * FINE)) as u8);
        }
    }
    pixels
}

fn inside(x: f64, y: f64) -> bool {
    let mut within = true;
    let mut nearest = f64::MAX;
    for n in 0..3 {
        let ((ax, ay), (bx, by)) = (CORNERS[n], CORNERS[(n + 1) % 3]);
        let (dx, dy) = (bx - ax, by - ay);
        within &= dx * (y - ay) - dy * (x - ax) >= 0.0;
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        nearest = nearest.min((x - ax - along * dx).hypot(y - ay - along * dy));
    }
    within || nearest <= ROUND
}

/// Gives the window and its button on the taskbar this logo.
#[cfg(windows)]
pub mod windows {
    use std::sync::{Mutex, PoisonError};

    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            CreateIcon, DestroyIcon, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, SM_CXICON,
            SM_CXSMICON, SendMessageW, WM_SETICON,
        },
    };

    /// Those made here, as numbers. The first ones of the window belong to its library.
    static SHOWN: Mutex<[isize; 2]> = Mutex::new([0; 2]);

    /// `window` is the handle as a number, so that any thread can hold it.
    pub fn show(window: isize, accent: &str) {
        let Some(accent) = super::parse(accent) else {
            return;
        };
        let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let kinds = [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)];
        for ((kind, metric), shown) in kinds.into_iter().zip(shown.iter_mut()) {
            // SAFETY: only reads a number. Twice the size stays sharp on a scaled screen.
            let size = unsafe { GetSystemMetrics(metric) }.clamp(16, 128) as u32 * 2;
            let mut pixels = super::draw(size, accent);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            // The opacity is in the pixels, so the old kind of mask hides nothing.
            let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
            // SAFETY: both buffers have the size that these numbers say. A window that is gone
            // makes the message fail. The icon from before is no longer shown after it.
            unsafe {
                let Ok(icon) = CreateIcon(
                    None,
                    size as i32,
                    size as i32,
                    1,
                    32,
                    mask.as_ptr(),
                    pixels.as_ptr(),
                ) else {
                    return;
                };
                SendMessageW(
                    HWND(window as _),
                    WM_SETICON,
                    Some(WPARAM(kind as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
                let before = std::mem::replace(shown, icon.0 as isize);
                if before != 0 {
                    let _ = DestroyIcon(HICON(before as _));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_colours() {
        assert_eq!(parse("#038387"), Some([0x03, 0x83, 0x87]));
        for wrong in ["", "038387", "#03838", "#zzzzzz", "#0383877"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    /// `theme.spec.ts` expects the same of the interface.
    #[test]
    fn has_the_tones_of_the_interface() {
        let hex = |accent: &str| {
            tones(parse(accent).unwrap()).map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
        };
        assert_eq!(hex("#0078d4"), ["#0078d4", "#7fbbe9"]);
        assert_eq!(hex("#ffb900"), ["#ffb900", "#ffdc7f"]);
        assert_eq!(hex("#000000"), ["#4d4d4d", "#a6a6a6"]);
    }

    #[test]
    fn draws_two_parts_on_nothing() {
        let accent = [0x03, 0x83, 0x87];
        let [front, behind] = tones(accent);
        for size in [16, 32, 256] {
            let pixels = draw(size, accent);
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let at = |x: f64, y: f64| {
                let place = |v: f64| (v / SHEET * f64::from(size)) as u32;
                let start = ((place(y) * size + place(x)) * 4) as usize;
                <[u8; 4]>::try_from(&pixels[start..start + 4]).unwrap()
            };
            assert_eq!(at(1.0, 1.0)[3], 0);
            assert_eq!(at(60.0, 8.0)[3], 0);
            assert_eq!(at(12.0, 32.0), [behind[0], behind[1], behind[2], 255]);
            assert_eq!(at(36.0, 32.0), [front[0], front[1], front[2], 255]);
        }
        let pixels = draw(256, accent);
        assert_eq!(pixels[(128 * 256 + 87) * 4 + 3], 0, "between both parts");
    }
}
