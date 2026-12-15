//! Some sources (AnimeSama…) glue 2 or 3 consecutive manga pages into one tall image, which a reader
//! then shows tiny. `split_stacked` cuts such images back at the page boundaries. Every other image,
//! side-by-side spreads included, is kept byte for byte.

use std::fs::File;
use std::io::{self, Cursor, Read, Write};
use std::path::Path;

/// More than this many pages in one image is a webtoon strip, not glued pages.
const MAX_PARTS: u32 = 4;
/// How far each cut piece may be from a single page's shape.
const TOLERANCE: f64 = 0.08;
/// Height / width of a manga page, when a chapter has no single page to measure.
const DEFAULT_RATIO: f64 = 1.42;

/// How many pages are glued in a `width`×`height` image, a single page being `page_ratio`
/// (height / width) tall; 1 when it is not a stack of whole pages.
pub fn stacked_parts(width: u32, height: u32, page_ratio: f64) -> u32 {
    if width == 0 {
        return 1;
    }
    let ratio = f64::from(height) / f64::from(width);
    let parts = (ratio / page_ratio).round();
    if !(2.0..=f64::from(MAX_PARTS)).contains(&parts)
        || (ratio / parts - page_ratio).abs() > TOLERANCE * page_ratio
    {
        return 1;
    }
    parts as u32
}

/// True when row `y` is one flat colour, as the margin between two pages is (white or black);
/// a drawing crossing the row never is.
fn blank_row(page: &image::GrayImage, y: u32) -> bool {
    let mut row: Vec<u8> = (0..page.width()).map(|x| page.get_pixel(x, y)[0]).collect();
    row.sort_unstable();
    let median = i16::from(row[row.len() / 2]);
    let close = row
        .iter()
        .filter(|v| (i16::from(**v) - median).abs() <= 24)
        .count();
    close * 100 >= row.len() * 97
}

/// The page boundaries of an image of `parts` glued pages: each must fall in a margin, unless the
/// image is exactly `parts` pages of the chapter's page height (pages drawn to the edge have no margin).
fn seams(page: &image::DynamicImage, parts: u32, page_height: Option<u32>) -> Option<Vec<u32>> {
    let height = page.height();
    let cuts: Vec<u32> = (1..parts).map(|part| height * part / parts).collect();
    if page_height
        .is_some_and(|h| height.is_multiple_of(parts) && (height / parts).abs_diff(h) * 100 <= h)
    {
        return Some(cuts);
    }
    let gray = page.to_luma8();
    cuts.iter()
        .all(|&y| blank_row(&gray, y - 1) || blank_row(&gray, y))
        .then_some(cuts)
}

/// Height of a single page of the chapter: the median height of its page-shaped images.
fn page_height(sizes: &[(u32, u32)]) -> Option<u32> {
    let mut heights: Vec<u32> = sizes
        .iter()
        .filter(|(w, h)| *w > 0 && (1.0..2.0).contains(&(f64::from(*h) / f64::from(*w))))
        .map(|(_, h)| *h)
        .collect();
    heights.sort_unstable();
    heights.get(heights.len() / 2).copied()
}

/// Shape of a single page of the chapter: the median of its images that are page-shaped.
fn page_ratio(sizes: &[(u32, u32)]) -> f64 {
    let mut singles: Vec<f64> = sizes
        .iter()
        .filter(|(w, _)| *w > 0)
        .map(|(w, h)| f64::from(*h) / f64::from(*w))
        .filter(|r| (1.0..2.0).contains(r))
        .collect();
    if singles.is_empty() {
        return DEFAULT_RATIO;
    }
    singles.sort_by(f64::total_cmp);
    singles[singles.len() / 2]
}

/// Writes to `out` the CBZ `src` with its glued pages cut apart (`005.jpg` → `005-1.jpg`,
/// `005-2.jpg`) and returns how many images were cut. With 0, nothing needed cutting and `out`
/// is not written.
pub fn split_stacked(src: &Path, out: &Path) -> io::Result<usize> {
    let mut archive = zip::ZipArchive::new(File::open(src)?).map_err(io::Error::other)?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(io::Error::other)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let size = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .ok()
            .and_then(|reader| reader.into_dimensions().ok());
        entries.push((name, bytes, size));
    }
    let sizes: Vec<_> = entries.iter().filter_map(|e| e.2).collect();
    let (ratio, height) = (page_ratio(&sizes), page_height(&sizes));
    let parts_of = |size: Option<(u32, u32)>| size.map_or(1, |(w, h)| stacked_parts(w, h, ratio));
    // Decoded only when its shape says glued; kept whole when a cut would cross a drawing.
    let mut cuts = Vec::new();
    for (_, bytes, size) in &entries {
        let parts = parts_of(*size);
        cuts.push(if parts > 1 {
            image::load_from_memory(bytes)
                .ok()
                .and_then(|page| seams(&page, parts, height).map(|seams| (page, seams)))
        } else {
            None
        });
    }
    let glued = cuts.iter().flatten().count();
    if glued == 0 {
        return Ok(0);
    }
    let mut zip = zip::ZipWriter::new(File::create(out)?);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for ((name, bytes, _), cut) in entries.iter().zip(&cuts) {
        let Some((page, seams)) = cut else {
            zip.start_file(name.as_str(), options)
                .map_err(io::Error::other)?;
            zip.write_all(bytes)?;
            continue;
        };
        let (width, height) = (page.width(), page.height());
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem);
        let bounds: Vec<u32> = std::iter::once(0)
            .chain(seams.iter().copied())
            .chain([height])
            .collect();
        for (part, edge) in bounds.windows(2).enumerate() {
            let (top, bottom) = (edge[0], edge[1]);
            let piece = page.crop_imm(0, top, width, bottom - top).into_rgb8();
            let mut encoded = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 90)
                .encode_image(&piece)
                .map_err(io::Error::other)?;
            zip.start_file(format!("{stem}-{}.jpg", part + 1), options)
                .map_err(io::Error::other)?;
            zip.write_all(&encoded)?;
        }
    }
    zip.finish().map_err(io::Error::other)?;
    Ok(glued)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_stacks_of_pages_count_as_glued() {
        let ratio = 1400.0 / 978.0;
        assert_eq!(stacked_parts(978, 2800, ratio), 2);
        assert_eq!(stacked_parts(765, 3300, 1100.0 / 765.0), 3);
        assert_eq!(stacked_parts(978, 1400, ratio), 1); // a page
        assert_eq!(stacked_parts(1968, 1400, ratio), 1); // a side-by-side spread stays whole
        assert_eq!(stacked_parts(1200, 1713, ratio), 1);
        assert_eq!(stacked_parts(978, 2300, ratio), 1); // tall, but not whole pages
        assert_eq!(stacked_parts(800, 16000, ratio), 1); // webtoon strip
    }

    #[test]
    fn glued_pages_are_cut_and_the_rest_is_kept_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("libris-pages-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = |w, h, shade: u8| {
            let mut bytes = Vec::new();
            image::RgbImage::from_pixel(w, h, image::Rgb([shade; 3]))
                .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                .unwrap();
            bytes
        };
        let stripes = |w, h| {
            let mut bytes = Vec::new();
            image::RgbImage::from_fn(w, h, |x, _| {
                image::Rgb([if x % 2 == 0 { 0 } else { 255 }; 3])
            })
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
            bytes
        };
        let pages = [
            ("001.png", png(100, 142, 10)),
            ("002.png", png(100, 284, 120)), // two glued pages
            ("003.png", png(200, 142, 200)), // a spread
            ("004.png", stripes(100, 290)), // about two pages tall, no margin at the middle: kept whole
        ];
        let src = dir.join("chapter.cbz");
        let mut zip = zip::ZipWriter::new(File::create(&src).unwrap());
        for (name, bytes) in &pages {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();

        let out = dir.join("split.cbz");
        assert_eq!(split_stacked(&src, &out).unwrap(), 1);
        let mut archive = zip::ZipArchive::new(File::open(&out).unwrap()).unwrap();
        let names: Vec<_> = archive.file_names().map(str::to_owned).collect();
        assert_eq!(
            names,
            ["001.png", "002-1.jpg", "002-2.jpg", "003.png", "004.png"]
        );
        let read = |archive: &mut zip::ZipArchive<File>, name: &str| {
            let mut bytes = Vec::new();
            archive
                .by_name(name)
                .unwrap()
                .read_to_end(&mut bytes)
                .unwrap();
            bytes
        };
        assert_eq!(read(&mut archive, "001.png"), pages[0].1);
        assert_eq!(read(&mut archive, "003.png"), pages[2].1);
        assert_eq!(read(&mut archive, "004.png"), pages[3].1);
        let half = image::load_from_memory(&read(&mut archive, "002-2.jpg")).unwrap();
        assert_eq!((half.width(), half.height()), (100, 142));

        // Nothing glued any more: nothing to do, nothing written.
        assert_eq!(split_stacked(&out, &dir.join("again.cbz")).unwrap(), 0);
        assert!(!dir.join("again.cbz").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
