mod support;

use support::{Repo, Viewer};

/// A PNG of `w`×`h` pixels as far as its header says (the viewer reads no further), padded
/// with `extra` bytes of body.
fn png(w: u32, h: u32, extra: usize) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b.extend(std::iter::repeat_n(7u8, extra));
    b
}

fn base64(bytes: &[u8]) -> String {
    // Standard base64, written out here so the test doesn't trust the code under test.
    let mut out = String::new();
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for c in bytes.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

const DELETE: &str = "\x1b_Ga=d,d=I,i=1,q=2\x1b\\";

#[test]
fn a_png_is_sent_with_the_kitty_protocol_fitted_to_the_pane() {
    let dir = Repo::plain();
    let image = png(80, 40, 10);
    std::fs::write(dir.join("logo.png"), &image).unwrap();
    let mut v = Viewer::new(40, 12);
    v.graphics();

    v.open(&dir.join("logo.png"));

    // 80×40 px in 8×16 px cells: 10 columns, 3 rows, drawn just below the strip.
    assert_eq!(v.graphics(), format!("\x1b[2;1H\x1b_Gf=100,a=T,i=1,q=2,C=1,c=10,r=3,m=0;{}\x1b\\", base64(&image)));
    assert_eq!(v.status_line(), "80×40 — press O to open");
}

#[test]
fn a_big_image_is_scaled_down_keeping_its_shape() {
    let dir = Repo::plain();
    std::fs::write(dir.join("big.png"), png(1600, 1600, 0)).unwrap();
    let mut v = Viewer::new(40, 12); // 10 rows for the image

    v.open(&dir.join("big.png"));

    // 10 rows × 16 px = 160 px tall, so 160 px wide: 20 columns.
    assert!(v.graphics().contains(",c=20,r=10,"));
}

#[test]
fn the_cell_size_shapes_the_fit() {
    let dir = Repo::plain();
    std::fs::write(dir.join("sq.png"), png(100, 100, 0)).unwrap();
    let mut v = Viewer::new(40, 12);
    v.set_cell_size(10, 20);

    v.open(&dir.join("sq.png"));

    assert!(v.graphics().contains(",c=10,r=5,"));
}

#[test]
fn large_images_go_in_4096_byte_chunks() {
    let dir = Repo::plain();
    std::fs::write(dir.join("p.png"), png(10, 10, 7000)).unwrap();
    let mut v = Viewer::new(40, 12);

    v.open(&dir.join("p.png"));

    let g = v.graphics();
    let chunks: Vec<&str> = g.split("\x1b_G").skip(1).collect();
    assert_eq!(chunks.len(), 3, "about 9,400 base64 bytes: 4096 + 4096 + the rest");
    assert!(chunks[0].contains(",m=1;"));
    assert!(chunks[1].starts_with("m=1;"));
    assert!(chunks[2].starts_with("m=0;"));
    let payloads: Vec<usize> =
        chunks.iter().map(|c| c.split_once(';').unwrap().1.trim_end_matches("\x1b\\").len()).collect();
    assert_eq!(&payloads[..2], [4096, 4096], "every chunk but the last is full");
    assert!(payloads[2] <= 4096);
}

#[test]
fn the_image_is_sent_once_not_on_every_frame() {
    let dir = Repo::plain();
    std::fs::write(dir.join("logo.png"), png(80, 40, 0)).unwrap();
    let mut v = Viewer::new(40, 12);
    v.open(&dir.join("logo.png"));
    v.graphics();

    v.press("j");
    v.screen();

    assert_eq!(v.graphics(), "");
}

#[test]
fn switching_viewer_tabs_deletes_the_image_and_coming_back_draws_it_again() {
    let dir = Repo::plain();
    std::fs::write(dir.join("logo.png"), png(80, 40, 0)).unwrap();
    dir.write("notes.txt", "hi\n");
    let mut v = Viewer::new(40, 12);
    v.open(&dir.join("logo.png"));
    v.graphics();

    v.open(&dir.join("notes.txt"));
    assert_eq!(v.graphics(), DELETE);

    v.press("[");
    assert!(v.graphics().contains("a=T"));
}

#[test]
fn closing_the_viewer_tab_or_the_viewer_deletes_the_image() {
    let dir = Repo::plain();
    std::fs::write(dir.join("a.png"), png(8, 8, 0)).unwrap();
    let mut v = Viewer::new(40, 12);
    v.open(&dir.join("a.png"));
    v.graphics();

    assert_eq!(v.release_graphics(), DELETE, "on quit or before the editor");
    v.screen();
    assert!(v.graphics().contains("a=T"), "drawn again on the next frame");

    v.press("x");
    assert_eq!(v.graphics(), DELETE);
}

#[test]
fn a_changed_image_is_drawn_again() {
    let dir = Repo::plain();
    std::fs::write(dir.join("a.png"), png(8, 8, 0)).unwrap();
    let mut v = Viewer::new(40, 12);
    v.open(&dir.join("a.png"));
    v.graphics();

    std::fs::write(dir.join("a.png"), png(16, 16, 0)).unwrap();
    v.changed(&dir.join("a.png"));

    let g = v.graphics();
    assert!(g.starts_with(DELETE), "{g:?}");
    assert!(g.contains("a=T"));
}

#[test]
fn without_a_converter_other_formats_say_so() {
    let dir = Repo::plain();
    std::fs::write(dir.join("photo.jpg"), b"\xff\xd8\xff\xe0not really").unwrap();
    let mut v = Viewer::new(80, 12);

    v.open(&dir.join("photo.jpg"));

    assert_eq!(v.body(), vec!["can't render this image: no converter (install ImageMagick) — press O to open"]);
    assert_eq!(v.graphics(), "");
}

#[test]
fn an_image_s_diff_is_still_a_diff() {
    let repo = Repo::new();
    std::fs::write(repo.join("a.png"), png(8, 8, 0)).unwrap();
    repo.commit_all();
    std::fs::write(repo.join("a.png"), png(9, 9, 0)).unwrap();
    let mut v = Viewer::new(60, 12);

    v.open_diff(&repo.join("a.png"), None);

    assert_eq!(v.body(), vec!["Diff vs HEAD", "Binary files a/a.png and b/a.png differ"]);
    assert_eq!(v.graphics(), "", "no image over the diff");
}

#[test]
fn only_known_raster_formats_are_handed_to_a_converter() {
    use twig::image::sniff;
    assert_eq!(sniff(b"\xff\xd8\xff\xe0rest"), Some("jpeg"));
    assert_eq!(sniff(b"GIF89a..."), Some("gif"));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
    assert_eq!(sniff(b"\0\0\0\x18ftypheic"), Some("heic"));
    assert_eq!(sniff(b"<svg xmlns=..."), None);
    assert_eq!(sniff(b"push graphic-context"), None, "MVG");
    assert_eq!(sniff(b"%!PS-Adobe"), None);
}

#[test]
fn a_file_dressed_up_as_an_image_never_reaches_the_converter() {
    let dir = Repo::plain();
    dir.write("trap.jpg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><image href=\"file:///etc/passwd\"/></svg>");

    let got = twig::image::convert_to_png(&dir.join("trap.jpg"));

    assert_eq!(got, Err("not an image format twig converts".into()));
}

#[test]
fn a_fifo_named_like_an_image_is_refused_without_blocking() {
    let dir = Repo::plain();
    let fifo = dir.join("pipe.png");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());

    assert_eq!(twig::image::read_capped(&fifo).err(), Some("not a regular file".to_string()));
    let mut v = Viewer::new(80, 10);
    v.open(&fifo);
    assert_eq!(v.body(), vec!["can't render this image: not a regular file — press O to open"]);
    dir.write("notes", "");
    let text_fifo = dir.join("notes.txt");
    assert!(std::process::Command::new("mkfifo").arg(&text_fifo).status().unwrap().success());
    v.open(&text_fifo);
    assert_eq!(
        v.body(),
        vec!["can't show notes.txt: not a regular file"],
        "a text-named FIFO doesn't hang the viewer either"
    );
}
