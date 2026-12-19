use image::{ExtendedColorType, ImageEncoder};
use once_cell::sync::Lazy;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Serialize)]
pub struct Artwork {
    pub src: String,
    pub thumbnail: String,
    pub srcset: String,
    pub width: u32,
    pub height: u32,
    pub alt: String,
    pub best: bool,
    #[serde(skip)]
    code: u32,
}

#[derive(Clone)]
struct Thumbnail {
    src: String,
    srcset: String,
    width: u32,
    height: u32,
}

static THUMBNAILS: Lazy<Mutex<HashMap<String, Thumbnail>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

// Generated once, then refreshed only when the source image is newer.
fn make_thumbnail(dir: &str, name: &str) -> Option<Thumbnail> {
    let key = format!("{dir}{name}");
    if let Some(cached) = THUMBNAILS.lock().unwrap().get(&key).cloned() {
        return Some(cached);
    }

    let src_path = format!("static/images/art/{dir}{name}");
    let img = image::open(&src_path).ok()?;
    let (width, height) = (img.width(), img.height());
    let stem = name.rsplit_once('.')?.0;
    let has_alpha = img.color().has_alpha();
    let extension = if has_alpha { "webp" } else { "jpg" };
    let writable = std::fs::create_dir_all("static/images/art/thumbs").is_ok();
    let mtime = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut urls = Vec::new();
    let mut previous_width = 0;

    for target_width in [400, 800] {
        let w = target_width.min(width);
        if w == previous_width {
            continue;
        }
        previous_width = w;
        let h = ((height as u64 * w as u64 / width as u64).max(1)) as u32;
        let path = format!("static/images/art/thumbs/{stem}-{w}.{extension}");
        let fresh = mtime(&path)
            .zip(mtime(&src_path))
            .is_some_and(|(thumb, source)| thumb >= source);

        if !fresh {
            if !writable {
                continue;
            }
            let small = image::imageops::thumbnail(&img, w, h);
            let mut buf = Vec::new();
            let encoded = if has_alpha {
                image::codecs::webp::WebPEncoder::new_lossless(&mut buf).write_image(
                    small.as_raw(),
                    w,
                    h,
                    ExtendedColorType::Rgba8,
                )
            } else {
                let rgb = image::DynamicImage::ImageRgba8(small).into_rgb8();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85).write_image(
                    rgb.as_raw(),
                    w,
                    h,
                    ExtendedColorType::Rgb8,
                )
            };
            if encoded.is_err() || std::fs::write(&path, buf).is_err() {
                continue;
            }
        }
        urls.push((format!("/{path}"), w));
    }

    let thumbnail = Thumbnail {
        src: urls
            .first()
            .map(|(url, _)| url.clone())
            .unwrap_or_else(|| format!("/{src_path}")),
        srcset: urls
            .iter()
            .map(|(url, w)| format!("{url} {w}w"))
            .collect::<Vec<_>>()
            .join(", "),
        width,
        height,
    };
    THUMBNAILS.lock().unwrap().insert(key, thumbnail.clone());
    Some(thumbnail)
}

fn read_art_dir(dir: &str, best: bool, artworks: &mut Vec<Artwork>) {
    if let Ok(rd) = std::fs::read_dir(format!("static/images/art/{dir}")) {
        let generated = rd
            .flatten()
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let (stem, ext) = name.rsplit_once('.')?;
                if !matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "webp" | "png" | "jpg" | "jpeg" | "gif" | "avif"
                ) {
                    return None;
                }
                let code: u32 = stem
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0);
                let alt = stem
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-')
                    .replace('-', " ");
                let thumbnail = make_thumbnail(dir, &name)?;
                Some(Artwork {
                    src: format!("/static/images/art/{dir}{name}"),
                    thumbnail: thumbnail.src,
                    srcset: thumbnail.srcset,
                    width: thumbnail.width,
                    height: thumbnail.height,
                    alt,
                    best,
                    code,
                })
            })
            .collect::<Vec<_>>();
        artworks.extend(generated);
    }
}

pub fn get_artworks() -> Vec<Artwork> {
    let mut artworks = Vec::new();
    read_art_dir("", false, &mut artworks);
    read_art_dir("best/", true, &mut artworks);
    artworks.sort_by_key(|a| a.code);
    artworks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_real_responsive_thumbnails() {
        let artworks = get_artworks();
        assert!(!artworks.is_empty());
        assert!(artworks.iter().any(|art| art.srcset.contains(" 800w")));

        for art in artworks {
            assert!(art.width > 0 && art.height > 0);
            assert!(!art.srcset.is_empty());
            for candidate in art.srcset.split(", ") {
                let (url, width) = candidate.rsplit_once(' ').unwrap();
                let expected_width: u32 = width.strip_suffix('w').unwrap().parse().unwrap();
                let path = url.trim_start_matches('/');
                assert_eq!(image::image_dimensions(path).unwrap().0, expected_width);
            }
        }
    }
}
