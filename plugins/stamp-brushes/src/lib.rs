//! Stamp Brushes: a plugin that comes with brushes. As it first starts (with a project open) it
//! draws its stamps (a star, a heart, a triangle, a dot and a diamond, each a grey picture of its
//! own), makes them a collection file of the app's own kind and takes it into the brush library
//! through `brushes.import`; a row on its card adds the collection again.
//!
//! The file: a zip of one folder holding `lib` (the pictures' list), `data` (the collection),
//! `Brushes/<id>` (each brush's settings) and `Textures/<id>` (each picture, a grey PNG, white
//! paints). Everything here is drawn by this code.

use tooncraft_plugin::serde_json::{Value, json};
use tooncraft_plugin::{Plugin, Result, base64, brushes, call, commands, document, events, storage, ui};

/// A stamp's picture's side, pixels, and how many samples a pixel takes each way.
const SIDE: usize = 128;
const SAMPLES: usize = 2;
/// What is kept once the collection went in.
const IMPORTED: &str = "imported";

#[derive(Default)]
struct Stamps;

// ---- the stamps

/// The star's ten corners: five points up, the inner corners 0.42 of the way out.
fn star_corners() -> Vec<(f32, f32)> {
    (0..10)
        .map(|i| {
            let r = if i % 2 == 0 { 0.95 } else { 0.4 };
            let a = i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
            (r * a.cos(), r * a.sin() + 0.05)
        })
        .collect()
}

/// Whether point (`x`, `y`) (-1..1 each way, y down) is inside stamp `shape` (`star`: its corners).
fn inside(shape: &str, x: f32, y: f32, star: &[(f32, f32)]) -> bool {
    match shape {
        "dot" => x * x + y * y <= 0.81,
        "diamond" => x.abs() / 0.7 + y.abs() <= 0.95,
        // pointing up, its base at 0.8
        "triangle" => (-0.9..=0.8).contains(&y) && x.abs() <= (y + 0.9) / 1.7 * 0.95,
        "heart" => {
            // the classic curve (x² + y² − 1)³ − x² y³ ≤ 0, turned the right way up and fitted
            let (hx, hy) = (x * 1.2, -y * 1.2 + 0.25);
            let a = hx * hx + hy * hy - 1.0;
            a * a * a - hx * hx * hy * hy * hy <= 0.0
        }
        "star" => {
            // crossings of a ray to the right
            let mut inside = false;
            for i in 0..star.len() {
                let (x0, y0) = star[i];
                let (x1, y1) = star[(i + 1) % star.len()];
                if (y0 > y) != (y1 > y) && x < x0 + (y - y0) / (y1 - y0) * (x1 - x0) {
                    inside = !inside;
                }
            }
            inside
        }
        _ => false,
    }
}

/// Stamp `shape` drawn: `SIDE` × `SIDE` grey values, white paints, its edges smoothed.
fn draw(shape: &str) -> Vec<u8> {
    let star = star_corners();
    let mut out = Vec::with_capacity(SIDE * SIDE);
    let n = (SAMPLES * SAMPLES) as f32;
    for py in 0..SIDE {
        for px in 0..SIDE {
            let mut hits = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = ((px * SAMPLES + sx) as f32 + 0.5) / (SIDE * SAMPLES) as f32 * 2.0 - 1.0;
                    let y = ((py * SAMPLES + sy) as f32 + 0.5) / (SIDE * SAMPLES) as f32 * 2.0 - 1.0;
                    hits += usize::from(inside(shape, x, y, &star));
                }
            }
            out.push((hits as f32 / n * 255.0).round() as u8);
        }
    }
    out
}

// ---- the file: CRC-32, a grey PNG, a stored zip

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0_u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = !0_u32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &d in data {
        a = (a + u32::from(d)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// `grey` (`w` × `h`) as a PNG: 8-bit grey, its picture in stored deflate blocks.
fn png(w: usize, h: usize, grey: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w + 1) * h);
    for row in grey.chunks(w) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut both = kind.to_vec();
        both.extend_from_slice(data);
        out.extend_from_slice(&both);
        out.extend_from_slice(&crc32(&both).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&(w as u32).to_be_bytes());
    head.extend_from_slice(&(h as u32).to_be_bytes());
    head.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// `entries` as a zip, stored.
fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let at = out.len() as u32;
        let crc = crc32(data);
        let common = |h: &mut Vec<u8>| {
            h.extend_from_slice(&20_u16.to_le_bytes());
            h.extend_from_slice(&0x0800_u16.to_le_bytes());
            h.extend_from_slice(&0_u16.to_le_bytes());
            h.extend_from_slice(&[0, 0, 0x21, 0]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0_u16.to_le_bytes());
        };
        out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        common(&mut central);
        // the comment's length, the disk, the internal and the external attributes
        central.extend_from_slice(&[0; 6]);
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&at.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

/// The brushes: their shape, name and how they scatter.
const BRUSHES: [(&str, &str, f32); 5] = [
    ("star", "Star Stamp", 1.4),
    ("heart", "Heart Stamp", 1.3),
    ("triangle", "Triangle Stamp", 1.2),
    ("dot", "Dot Stamp", 1.1),
    ("diamond", "Diamond Stamp", 1.2),
];
const PREFIX: &str = "io.github.artcraftandroid.stamp-brushes";

/// The collection file.
fn collection() -> Vec<u8> {
    let folder = format!("{PREFIX}.collection");
    let mut entries = Vec::new();
    let textures: Vec<Value> = BRUSHES
        .iter()
        .map(|(shape, name, _)| {
            json!({ "v": 1, "id": format!("{PREFIX}.{shape}"), "name": name, "ty": 0,
                    "rs": { "w": SIDE, "h": SIDE } })
        })
        .collect();
    entries.push((
        format!("{folder}/lib"),
        json!({ "v": 1, "collections": [], "textures": textures }).to_string().into_bytes(),
    ));
    let ids: Vec<String> = BRUSHES.iter().map(|(shape, _, _)| format!("{PREFIX}.brush.{shape}")).collect();
    entries.push((
        format!("{folder}/data"),
        json!({ "id": folder, "name": "Stamps", "brushes": ids }).to_string().into_bytes(),
    ));
    for ((shape, name, spacing), id) in BRUSHES.iter().zip(&ids) {
        let brush = json!({
            "v": 3, "id": id, "name": name, "shapeTexture": format!("{PREFIX}.{shape}"),
            "spacing": spacing, "scatter": 0.6, "sizeJitter": 0.35, "rotationJitter": 1.0,
            "opacityJitter": 0.1, "minSize": 4, "maxSize": 160, "defaultSize": 40,
            "sizePressureControl": 0.4, "smoothing": 0.2,
        });
        entries.push((format!("{folder}/Brushes/{id}"), brush.to_string().into_bytes()));
    }
    for (shape, _, _) in BRUSHES {
        entries.push((format!("{folder}/Textures/{PREFIX}.{shape}"), png(SIDE, SIDE, &draw(shape))));
    }
    zip(&entries)
}

impl Stamps {
    /// The collection taken into the library as the plugin first runs: whether it is in (not with no
    /// project open yet). The app takes it in and notes that it did in one call: turned off just
    /// then, the plugin doesn't bring it again.
    fn add_first(&self) -> bool {
        let file = json!({ "name": "Stamps.tsbrushes", "data": base64::encode(&collection()), "once": IMPORTED });
        let ok = call("brushes.import", &file).is_ok();
        if ok {
            // (an app that doesn't know `once` notes nothing itself)
            let _ = storage::set(IMPORTED, json!(1));
        }
        ok
    }

    /// The collection taken into the library, again if it is there: whether it went in.
    fn add(&self) -> bool {
        let ok = brushes::import("Stamps.tsbrushes", &collection()).is_ok();
        if ok {
            let _ = storage::set(IMPORTED, json!(1));
        }
        ok
    }
}

impl Plugin for Stamps {
    fn start(&mut self) -> Result<()> {
        commands::register("add", "Add the Stamp Brushes")?;
        ui::menu_item("add", "Add the Stamp Brushes Again", "add", ui::Place::Card)?;
        // (drawn only with a project open: the library is the open session's)
        let open = document::info().map(|d| d.open).unwrap_or(false);
        if storage::get(IMPORTED)?.is_none() && !(open && self.add_first()) {
            // no project open yet: added as one opens
            events::subscribe(&[events::DOCUMENT_OPEN])?;
        }
        Ok(())
    }

    fn command(&mut self, name: &str, _args: Value) {
        if name == "add" && self.add() {
            let _ = ui::notice("The stamp brushes are in the brush library");
        }
    }

    fn event(&mut self, event: &str, _fields: Value) {
        if event == events::DOCUMENT_OPEN && storage::get(IMPORTED).ok().flatten().is_none() && self.add_first() {
            let _ = events::unsubscribe(&[events::DOCUMENT_OPEN]);
        }
    }
}

tooncraft_plugin::export!(Stamps);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_stamp_paints_some_of_its_square_and_none_of_its_corners() {
        for (shape, _, _) in BRUSHES {
            let grey = draw(shape);
            let painted = grey.iter().filter(|g| **g > 128).count() as f32 / grey.len() as f32;
            assert!((0.2..0.8).contains(&painted), "{shape}: {painted}");
            assert_eq!(grey[0], 0, "{shape}");
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
