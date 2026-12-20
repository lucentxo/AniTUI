use image::{imageops::FilterType, DynamicImage, ImageFormat};
use ratatui::layout::Rect;
use ratatui_image::FontSize;
use std::collections::HashMap;
use std::io::{Cursor, Result as IoResult, Write};

const CHUNK_SIZE: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Poster,
    EpisodeThumb,
}

impl Slot {
    fn image_id(self) -> u32 {
        match self {
            Slot::Poster => 41001,
            Slot::EpisodeThumb => 41002,
        }
    }
}

pub struct Request {
    pub slot: Slot,
    pub key: u64,
    pub area: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ActivePlacement {
    key: u64,
    area: Rect,
}

#[derive(Default)]
pub struct DirectKitty {
    active: HashMap<Slot, ActivePlacement>,
    pending: Vec<Request>,
    encoded: HashMap<(Slot, u64, u32, u32), Vec<u8>>,
}

impl DirectKitty {
    pub fn begin_frame(&mut self) {
        self.pending.clear();
    }

    pub fn request(&mut self, slot: Slot, key: u64, area: Rect) {
        if area.width > 0 && area.height > 0 {
            self.pending.push(Request { slot, key, area });
        }
    }

    pub fn clear_all(&mut self, out: &mut impl Write) -> IoResult<()> {
        if !self.active.is_empty() {
            for slot in self.active.keys() {
                write!(out, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", slot.image_id())?;
            }
            out.flush()?;
            self.active.clear();
        }
        Ok(())
    }

    pub fn flush<'a>(
        &mut self,
        out: &mut impl Write,
        font_size: FontSize,
        lookup: impl Fn(Slot, u64) -> Option<&'a DynamicImage>,
    ) -> IoResult<()> {
        let mut wrote = false;

        // Delete any slot no longer requested or whose key/area changed.
        let to_remove: Vec<Slot> = self
            .active
            .iter()
            .filter_map(|(&slot, &active)| {
                let keep = self
                    .pending
                    .iter()
                    .any(|req| req.slot == slot && req.key == active.key && req.area == active.area);
                (!keep).then_some(slot)
            })
            .collect();

        for slot in to_remove {
            write!(out, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", slot.image_id())?;
            self.active.remove(&slot);
            wrote = true;
        }

        // Transmit & place any new or changed request.
        let pending = std::mem::take(&mut self.pending);
        for req in pending {
            if self.active.get(&req.slot) == Some(&ActivePlacement { key: req.key, area: req.area }) {
                continue;
            }
            let Some(img) = lookup(req.slot, req.key) else {
                continue;
            };
            let (cols, rows, target_x, target_y, max_w, max_h) = fit_area(img.width(), img.height(), font_size, req.area);
            let cache_key = (req.slot, req.key, max_w, max_h);
            let png = if let Some(cached) = self.encoded.get(&cache_key) {
                cached
            } else {
                let resized = if img.width() > max_w || img.height() > max_h {
                    img.resize(max_w, max_h, FilterType::Triangle)
                } else {
                    img.clone()
                };
                let mut buf = Vec::new();
                if resized.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).is_err() {
                    continue;
                }
                if self.encoded.len() > 16 {
                    self.encoded.clear();
                }
                self.encoded.insert(cache_key, buf);
                self.encoded.get(&cache_key).expect("just inserted")
            };

            let b64 = encode_base64(png);
            let id = req.slot.image_id();
            write!(out, "\x1b7\x1b[{};{}H", target_y + 1, target_x + 1)?;
            let chunks: Vec<&[u8]> = b64.as_bytes().chunks(CHUNK_SIZE).collect();
            for (idx, chunk) in chunks.iter().enumerate() {
                let more = u8::from(idx + 1 < chunks.len());
                let chunk_str = std::str::from_utf8(chunk).unwrap_or("");
                if idx == 0 {
                    write!(
                        out,
                        "\x1b_Ga=T,f=100,t=d,q=2,i={id},c={cols},r={rows},C=1,m={more};{chunk_str}\x1b\\"
                    )?;
                } else {
                    write!(out, "\x1b_Gm={more};{chunk_str}\x1b\\")?;
                }
            }
            write!(out, "\x1b8")?;
            self.active.insert(
                req.slot,
                ActivePlacement {
                    key: req.key,
                    area: req.area,
                },
            );
            wrote = true;
        }

        if wrote {
            out.flush()?;
        }
        Ok(())
    }
}

fn fit_area(img_w: u32, img_h: u32, font_size: FontSize, area: Rect) -> (u16, u16, u16, u16, u32, u32) {
    let fw = font_size.width.max(1);
    let fh = font_size.height.max(1);
    let max_px_w = u32::from(area.width) * u32::from(fw);
    let max_px_h = u32::from(area.height) * u32::from(fh);
    if img_w == 0 || img_h == 0 || max_px_w == 0 || max_px_h == 0 {
        return (area.width, area.height, area.x, area.y, max_px_w.max(1), max_px_h.max(1));
    }
    let scale = (max_px_w as f64 / img_w as f64).min(max_px_h as f64 / img_h as f64);
    let px_w = (img_w as f64 * scale).max(1.0);
    let px_h = (img_h as f64 * scale).max(1.0);
    let cols = (px_w / fw as f64).round().clamp(1.0, area.width as f64) as u16;
    let rows = (px_h / fh as f64).round().clamp(1.0, area.height as f64) as u16;
    let x = area.x + area.width.saturating_sub(cols) / 2;
    let y = area.y + area.height.saturating_sub(rows) / 2;
    (cols, rows, x, y, max_px_w, max_px_h)
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_standard_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn fit_area_preserves_aspect_ratio_and_centers() {
        let (cols, rows, x, y, _, _) = fit_area(200, 300, FontSize::new(10, 20), Rect::new(2, 4, 20, 14));
        assert!(cols <= 20 && rows <= 14);
        assert!(x >= 2 && y >= 4);
        assert!(cols < 20, "portrait cover should be narrower than wide area");
    }
}
