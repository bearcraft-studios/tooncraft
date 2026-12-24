//! The pictures on the plugin store's cards and pages (`docs/plugins.md`): read one after the other
//! on a thread of their own once they are to show, so the words are there first, and one shown over
//! the whole window when it is clicked.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use egui::{Color32, Id, Order, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use tooncraft_core::plugins::registry::PluginRegistry;

/// Where a picture shows: a card, a plugin's page, the whole window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    Card,
    Page,
    Window,
}

impl Size {
    /// The most pixels along a side it is read at.
    fn side(self) -> u32 {
        match self {
            Size::Card => 480,
            Size::Page => 1600,
            Size::Window => 4096,
        }
    }
}

/// A picture asked for: its address, and where it is to show.
type Asked = (String, Size);

type Came = (Asked, Option<TextureHandle>);

/// The pictures read (none: it can't be had), those asked for, and the one open over the window.
#[derive(Default)]
pub struct Pictures {
    pictures: HashMap<Asked, Option<TextureHandle>>,
    wanted: VecDeque<Asked>,
    reading: Option<Asked>,
    came: Arc<Mutex<Vec<Came>>>,
    /// A page left since: what was being read for it isn't kept.
    left: bool,
    opened: Option<String>,
}

/// A picture's place: still coming, here, or nowhere (it can't be had).
pub enum At {
    Coming,
    Here(TextureHandle),
    Missing,
}

/// The picture in `bytes` (a PNG, JPEG or WebP the core checked), its longer side at most `side`
/// pixels; none if it doesn't read.
fn decoded(bytes: &[u8], side: u32) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(reader.format()?, image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let picture = if picture.width().max(picture.height()) > side { picture.thumbnail(side, side) } else { picture };
    let rgba = picture.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

impl Pictures {
    /// What came back, taken in, and the next one asked for through `registry`.
    pub fn poll(&mut self, ctx: &egui::Context, registry: impl FnOnce() -> Arc<PluginRegistry>) {
        for (key, picture) in std::mem::take(&mut *self.came.lock().unwrap_or_else(|e| e.into_inner())) {
            self.reading = None;
            if key.1 == Size::Card || !std::mem::take(&mut self.left) {
                self.pictures.insert(key, picture);
            }
        }
        if self.reading.is_some() {
            return;
        }
        let Some(key) = self.wanted.pop_front() else { return };
        self.reading = Some(key.clone());
        self.left = false;
        let (registry, came, ctx) = (registry(), Arc::clone(&self.came), ctx.clone());
        std::thread::spawn(move || {
            let read = registry.load_picture(key.0.clone()).and_then(|p| decoded(&p.bytes, key.1.side()));
            let picture = read.map(|p| ctx.load_texture("store picture", p, egui::TextureOptions::LINEAR));
            came.lock().unwrap_or_else(|e| e.into_inner()).push((key, picture));
            ctx.request_repaint();
        });
    }

    /// The picture at `address` for a place of `size`, asked for if it isn't here.
    pub fn at(&mut self, ctx: &egui::Context, address: &str, size: Size) -> At {
        let key = (address.to_owned(), size);
        match self.pictures.get(&key) {
            Some(Some(picture)) => At::Here(picture.clone()),
            Some(None) => At::Missing,
            None => {
                if self.reading.as_ref() != Some(&key) && !self.wanted.contains(&key) {
                    // the one opened before the rest of its page
                    if size == Size::Window {
                        self.wanted.push_front(key);
                    } else {
                        self.wanted.push_back(key);
                    }
                    ctx.request_repaint();
                }
                At::Coming
            }
        }
    }

    /// Whether the picture at `address` can't be had, as far as is known.
    pub fn missing(&self, address: &str, size: Size) -> bool {
        matches!(self.pictures.get(&(address.to_owned(), size)), Some(None))
    }

    /// Browse opened again: what couldn't be had is asked for again.
    pub fn ask_again(&mut self) {
        self.pictures.retain(|_, p| p.is_some());
    }

    /// A plugin's page left: its pictures go.
    pub fn leave_page(&mut self) {
        self.opened = None;
        self.left = self.reading.is_some();
        self.wanted.retain(|k| k.1 == Size::Card);
        self.pictures.retain(|k, _| k.1 == Size::Card);
    }

    pub fn open(&mut self, address: &str) {
        self.opened = Some(address.to_owned());
    }

    /// One shows over the window (tests).
    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.opened.is_some()
    }

    /// Whether every picture asked for has come.
    pub fn settled(&self) -> bool {
        self.reading.is_none() && self.wanted.is_empty()
    }

    /// How many pictures are here, read (tests).
    #[cfg(test)]
    pub fn have(&self) -> usize {
        self.pictures.values().filter(|p| p.is_some()).count()
    }

    /// The picture open, as large as the window takes it; a click closes it.
    pub fn over(&mut self, ctx: &egui::Context) {
        let Some(address) = self.opened.clone() else { return };
        // (the page's own until it is read larger)
        let picture = match self.at(ctx, &address, Size::Window) {
            At::Here(picture) => Some(picture),
            _ => self.pictures.get(&(address, Size::Page)).cloned().flatten(),
        };
        let screen = ctx.content_rect();
        let mut close = false;
        egui::Area::new(Id::unique("store picture")).fixed_pos(screen.min).order(Order::Tooltip).show(ctx, |ui| {
            let (area, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            close |= response.clicked();
            ui.painter().rect_filled(area, 0, Color32::from_black_alpha(230));
            if let Some(picture) = picture {
                let room = area.shrink(40.0);
                let size = fitted(picture.size_vec2(), room.size());
                draw(ui, &picture, Rect::from_center_size(room.center(), size), 0, whole());
            }
        });
        if close {
            self.opened = None;
            self.wanted.retain(|k| k.1 != Size::Window);
            self.pictures.retain(|k, _| k.1 != Size::Window);
        }
    }
}

fn whole() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// `size` made to fit in `room`, keeping its shape; never larger than it is.
pub fn fitted(size: egui::Vec2, room: egui::Vec2) -> egui::Vec2 {
    size * (room.x / size.x).min(room.y / size.y).min(1.0)
}

fn draw(ui: &Ui, picture: &TextureHandle, at: Rect, round: u8, part: Rect) {
    egui::Image::new((picture.id(), at.size())).corner_radius(round).uv(part).paint_at(ui, at);
}

/// `picture` filling `at`, its middle, in round corners: a card's.
pub fn draw_filling(ui: &Ui, picture: &TextureHandle, at: Rect) {
    let size = picture.size_vec2();
    let scale = (at.width() / size.x).max(at.height() / size.y);
    let part = vec2(at.width() / (size.x * scale), at.height() / (size.y * scale));
    draw(ui, picture, at, 10, Rect::from_center_size(pos2(0.5, 0.5), part));
}

/// `picture` whole at `at`, in round corners: a page's.
pub fn draw_whole(ui: &Ui, picture: &TextureHandle, at: Rect) {
    draw(ui, picture, at, 10, whole());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(picture: &image::RgbaImage, format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::from(picture.clone()).into_rgb8().write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_picture_reads_no_larger_than_its_place_and_only_as_a_png_jpeg_or_webp() {
        let picture = image::RgbaImage::from_pixel(1600, 1000, image::Rgba([200, 40, 40, 255]));
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg, image::ImageFormat::WebP] {
            let bytes = file(&picture, format);
            assert_eq!(decoded(&bytes, 480).map(|p| p.size), Some([480, 300]), "{format:?}");
            assert_eq!(decoded(&bytes, 1600).map(|p| p.size), Some([1600, 1000]), "{format:?}");
            // cut short: none, or what there was, and never a crash
            let _ = decoded(&bytes[..bytes.len() / 2], 480);
        }
        // another kind of picture (a GIF's or a BMP's first bytes)
        for other in [&b"GIF89a\x01\0\x01\0\0\0\0;"[..], &b"BM\x1e\0\0\0\0\0\0\0\x1a\0\0\0"[..]] {
            assert!(decoded(other, 480).is_none());
        }
        let wide = image::RgbaImage::new(4097, 1);
        assert!(decoded(&file(&wide, image::ImageFormat::Png), 480).is_none());
        assert!(decoded(b"<svg/>", 480).is_none());
    }

    #[test]
    fn a_picture_fits_its_room_in_its_own_shape_never_larger_than_it_is() {
        assert_eq!(fitted(vec2(1600.0, 1000.0), vec2(400.0, 400.0)), vec2(400.0, 250.0));
        assert_eq!(fitted(vec2(500.0, 1000.0), vec2(400.0, 400.0)), vec2(200.0, 400.0));
        assert_eq!(fitted(vec2(32.0, 32.0), vec2(400.0, 400.0)), vec2(32.0, 32.0));
    }
}
