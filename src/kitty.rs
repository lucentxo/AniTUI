use crate::media::Art;
use image::{DynamicImage, ImageFormat};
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

/// Places artwork with the kitty graphics protocol. Each slot keeps one image
/// in terminal memory; moving it only re-places it instead of re-sending it.
#[derive(Default)]
pub struct DirectKitty {
    active: HashMap<Slot, ActivePlacement>,
    uploaded: HashMap<Slot, u64>,
    pending: Vec<Request>,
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

    #[cfg(test)]
    pub fn pending_requests(&self) -> &[Request] {
        &self.pending
    }

    /// Deletes placements and frees image data for every slot.
    pub fn clear_all(&mut self, out: &mut impl Write) -> IoResult<()> {
        if !self.uploaded.is_empty() {
            for slot in self.uploaded.keys() {
                write!(out, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", slot.image_id())?;
            }
            out.flush()?;
            self.uploaded.clear();
            self.active.clear();
        }
        Ok(())
    }

    pub fn flush<'a>(
        &mut self,
        out: &mut impl Write,
        font_size: FontSize,
        lookup: impl Fn(Slot, u64) -> Option<&'a Art>,
    ) -> IoResult<()> {
        let mut wrote = false;

        // Hide any slot no longer requested or whose key/area changed; its data stays uploaded.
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
            write!(out, "\x1b_Ga=d,d=i,i={},q=2\x1b\\", slot.image_id())?;
            self.active.remove(&slot);
            wrote = true;
        }

        for req in &self.pending {
            let placement = ActivePlacement { key: req.key, area: req.area };
            if self.active.get(&req.slot) == Some(&placement) {
                continue;
            }
            let Some(art) = lookup(req.slot, req.key) else {
                continue;
            };
            let (cols, rows, x, y) = fit_area(art.image.width(), art.image.height(), font_size, req.area);
            let id = req.slot.image_id();
            write!(out, "\x1b7\x1b[{};{}H", y + 1, x + 1)?;
            if self.uploaded.get(&req.slot) == Some(&req.key) {
                write!(out, "\x1b_Ga=p,i={id},c={cols},r={rows},C=1,q=2\x1b\\")?;
            } else {
                let chunks: Vec<&[u8]> = art.png_base64.as_bytes().chunks(CHUNK_SIZE).collect();
                for (idx, chunk) in chunks.iter().enumerate() {
                    let more = u8::from(idx + 1 < chunks.len());
                    // Base64 is ASCII, so every chunk boundary is valid UTF-8.
                    let chunk = std::str::from_utf8(chunk).unwrap_or_default();
                    if idx == 0 {
                        write!(
                            out,
                            "\x1b_Ga=T,f=100,t=d,q=2,i={id},c={cols},r={rows},C=1,m={more};{chunk}\x1b\\"
                        )?;
                    } else {
                        write!(out, "\x1b_Gm={more};{chunk}\x1b\\")?;
                    }
                }
                self.uploaded.insert(req.slot, req.key);
            }
            write!(out, "\x1b8")?;
            self.active.insert(req.slot, placement);
            wrote = true;
        }

        if wrote {
            out.flush()?;
        }
        Ok(())
    }
}

/// PNG-encodes artwork for kitty transmission; run on worker threads, not the UI thread.
pub fn png_base64(image: &DynamicImage) -> image::ImageResult<String> {
    let mut png = Vec::new();
    image.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
    Ok(encode_base64(&png))
}

/// Largest cell box with the image's aspect ratio, centered in `area`.
fn fit_area(img_w: u32, img_h: u32, font_size: FontSize, area: Rect) -> (u16, u16, u16, u16) {
    let fw = f64::from(font_size.width.max(1));
    let fh = f64::from(font_size.height.max(1));
    if img_w == 0 || img_h == 0 {
        return (area.width, area.height, area.x, area.y);
    }
    let scale = (f64::from(area.width) * fw / f64::from(img_w)).min(f64::from(area.height) * fh / f64::from(img_h));
    let cols = (f64::from(img_w) * scale / fw).round().clamp(1.0, f64::from(area.width)) as u16;
    let rows = (f64::from(img_h) * scale / fh).round().clamp(1.0, f64::from(area.height)) as u16;
    let x = area.x + area.width.saturating_sub(cols) / 2;
    let y = area.y + area.height.saturating_sub(rows) / 2;
    (cols, rows, x, y)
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
        let (cols, rows, x, y) = fit_area(200, 300, FontSize::new(10, 20), Rect::new(2, 4, 20, 14));
        assert!(cols <= 20 && rows <= 14);
        assert!(x >= 2 && y >= 4);
        assert!(cols < 20, "portrait cover should be narrower than wide area");
    }

    #[test]
    fn moving_artwork_replaces_without_retransmitting() {
        let art = Art {
            image: DynamicImage::new_rgb8(4, 6),
            png_base64: "QUJD".into(),
        };
        let font = FontSize::new(10, 20);
        let mut kitty = DirectKitty::default();
        let mut frame = |area: Rect, key: u64| {
            let mut out = Vec::new();
            kitty.begin_frame();
            kitty.request(Slot::Poster, key, area);
            kitty.flush(&mut out, font, |_, _| Some(&art)).unwrap();
            String::from_utf8(out).unwrap()
        };
        let first = frame(Rect::new(0, 0, 10, 10), 1);
        assert!(first.contains("a=T") && first.contains("QUJD"));
        assert!(frame(Rect::new(0, 0, 10, 10), 1).is_empty(), "unchanged frame writes nothing");
        let moved = frame(Rect::new(5, 2, 10, 10), 1);
        assert!(moved.contains("d=i") && moved.contains("a=p") && !moved.contains("QUJD"));
        let replaced = frame(Rect::new(5, 2, 10, 10), 2);
        assert!(replaced.contains("a=T"), "new key must be re-sent");
    }
}
