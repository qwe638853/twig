//! Images for the viewer: loading them as PNG (converting other formats first) and drawing
//! them with the kitty graphics protocol.

use std::path::Path;
use std::process::{Command, Stdio};

/// Image files bigger than this are not drawn.
pub const MAX_IMAGE: u64 = 30 * 1024 * 1024;

/// The kitty image id the viewer uses for the one image it shows at a time.
const ID: u32 = 1;

/// Turns an image file into PNG bytes, or says why it can't.
pub type Converter = fn(&Path) -> Result<Vec<u8>, String>;

/// Whether `path` names an image the viewer draws.
pub fn is_image(path: &Path) -> bool {
    const EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "ico"];
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).is_some_and(|e| EXTS.contains(&e.as_str()))
}

/// The pixel size in a PNG's header, if `png` is a PNG.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

/// Converts with `sips` on macOS, else ImageMagick (`magick`, then `convert`).
pub fn convert_to_png(path: &Path) -> Result<Vec<u8>, String> {
    if cfg!(target_os = "macos") && crate::actions::on_path("sips") {
        let out = std::env::temp_dir().join(format!("twig-{}-{}.png", std::process::id(), nanos()));
        let ok = Command::new("sips")
            .args(["-s", "format", "png"])
            .arg(path)
            .arg("--out")
            .arg(&out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let png = std::fs::read(&out);
        let _ = std::fs::remove_file(&out);
        return match png {
            Ok(png) if ok => Ok(png),
            _ => Err("sips couldn't convert it".into()),
        };
    }
    for tool in ["magick", "convert"] {
        if !crate::actions::on_path(tool) {
            continue;
        }
        // `[0]`: the first frame of an animation. The path is absolute, so it can't be read
        // as one of ImageMagick's `format:` prefixes.
        let mut input = path.as_os_str().to_owned();
        input.push("[0]");
        let out = Command::new(tool).arg(input).arg("png:-").stdin(Stdio::null()).stderr(Stdio::null()).output();
        return match out {
            Ok(o) if o.status.success() && png_size(&o.stdout).is_some() => Ok(o.stdout),
            _ => Err(format!("{tool} couldn't convert it")),
        };
    }
    Err("no converter (install ImageMagick)".into())
}

/// For tests and machines without a converter: only PNG works.
pub fn no_converter(_: &Path) -> Result<Vec<u8>, String> {
    Err("no converter (install ImageMagick)".into())
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// How many cells an image of `w`×`h` pixels takes when fitted into `cols`×`rows` cells of
/// `cell` pixels, keeping its shape and never enlarging it.
pub fn fit(w: u32, h: u32, cols: u16, rows: u16, cell: (u32, u32)) -> (u16, u16) {
    let (cw, ch) = (cell.0.max(1) as f64, cell.1.max(1) as f64);
    let scale = (cols as f64 * cw / w.max(1) as f64).min(rows as f64 * ch / h.max(1) as f64).min(1.0);
    let c = ((w as f64 * scale / cw).ceil() as u16).clamp(1, cols.max(1));
    let r = ((h as f64 * scale / ch).ceil() as u16).clamp(1, rows.max(1));
    (c, r)
}

/// The bytes that draw `png` with its top-left at cell (`x`, `y`), `cols`×`rows` cells big:
/// cursor there, then the image in base64 chunks of at most 4096 bytes. `q=2` keeps the
/// terminal from answering; `C=1` leaves the cursor where it was.
pub fn place(png: &[u8], x: u16, y: u16, cols: u16, rows: u16) -> Vec<u8> {
    let data = crate::actions::base64(png);
    let chunks: Vec<&[u8]> = data.as_bytes().chunks(4096).collect();
    let mut out = format!("\x1b[{};{}H", y + 1, x + 1).into_bytes();
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        if i == 0 {
            out.extend(format!("\x1b_Gf=100,a=T,i={ID},q=2,C=1,c={cols},r={rows},m={more};").bytes());
        } else {
            out.extend(format!("\x1b_Gm={more};").bytes());
        }
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

/// The bytes that take the viewer's image off the screen and out of the terminal's memory.
pub fn delete() -> Vec<u8> {
    format!("\x1b_Ga=d,d=I,i={ID},q=2\x1b\\").into_bytes()
}
