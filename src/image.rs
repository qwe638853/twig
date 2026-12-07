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

/// The raster formats twig converts, by their first bytes, as ImageMagick's decoder name.
/// Anything else (SVG, MVG, PostScript, text...) is refused before a converter sees it.
pub fn sniff(head: &[u8]) -> Option<&'static str> {
    let at = |i: usize, sig: &[u8]| head.get(i..i + sig.len()) == Some(sig);
    match () {
        _ if at(0, b"\xff\xd8\xff") => Some("jpeg"),
        _ if at(0, b"GIF87a") || at(0, b"GIF89a") => Some("gif"),
        _ if at(0, b"RIFF") && at(8, b"WEBP") => Some("webp"),
        _ if at(0, b"BM") => Some("bmp"),
        _ if at(0, b"II*\0") || at(0, b"MM\0*") => Some("tiff"),
        _ if at(0, b"\0\0\x01\0") => Some("ico"),
        _ if at(4, b"ftyp") && (at(8, b"heic") || at(8, b"heix") || at(8, b"mif1") || at(8, b"msf1")) => Some("heic"),
        _ => None,
    }
}

/// Opens `path` for reading only if it is a regular file. `O_NONBLOCK`, so that opening a
/// FIFO (which would wait for a writer forever) returns at once and is then refused.
pub fn open_regular(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok(file)
}

/// Reads at most `MAX_IMAGE` bytes of a regular file, opened once, so a file that grows or
/// a FIFO can't get past the limit.
pub fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = open_regular(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_IMAGE {
        return Err(format!("over {} MB, too big to draw here", MAX_IMAGE / (1024 * 1024)));
    }
    Ok(bytes)
}

/// Converts with `sips` on macOS, else ImageMagick (`magick`, then `convert`), only formats
/// `sniff` recognises, and never accepting more than `MAX_IMAGE` bytes of PNG back.
pub fn convert_to_png(path: &Path) -> Result<Vec<u8>, String> {
    let head = read_capped(path)?;
    let Some(coder) = sniff(&head) else { return Err("not an image format twig converts".into()) };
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
        let png = read_capped(&out);
        let _ = std::fs::remove_file(&out);
        return match png {
            Ok(png) if ok && png_size(&png).is_some() => Ok(png),
            Err(why) if ok => Err(why),
            _ => Err("sips couldn't convert it".into()),
        };
    }
    for tool in ["magick", "convert"] {
        if !crate::actions::on_path(tool) {
            continue;
        }
        // The decoder is named explicitly, so ImageMagick can't pick another one from the
        // contents; `[0]` is the first frame of an animation.
        let mut input = std::ffi::OsString::from(format!("{coder}:"));
        input.push(path.as_os_str());
        input.push("[0]");
        let out = Command::new(tool).arg(input).arg("png:-").stdin(Stdio::null()).stderr(Stdio::null()).output();
        return match out {
            Ok(o) if o.status.success() && o.stdout.len() as u64 <= MAX_IMAGE && png_size(&o.stdout).is_some() => {
                Ok(o.stdout)
            }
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
