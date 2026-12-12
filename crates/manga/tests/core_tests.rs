use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;

use patchouli_manga::archive::{
    ArchiveFormat, Cb7Archive, CbrArchive, CbzArchive, FolderArchive, PageArchive, detect_format,
    open_archive,
};
use patchouli_manga::model::{
    PageDim, ReadingMode, SourceConfig, Spread, compute_spreads, spread_index_for_page,
};
use patchouli_manga::pipeline::{
    DecodedPage, MAX_TEXTURE_DIM, PageWindowCache, PrefetchPlanner, decode_and_slice,
    decode_to_tiles, probe_dimensions,
};
use patchouli_manga::recognize::{natural_cmp, parse_chapter_filename, parse_comic_info};
use patchouli_manga::source::{LocalSource, MangaSource};

fn make_png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(width, height, Rgba(color));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .expect("encode png");
    out.into_inner()
}

fn write_sample_cbz(path: &Path, include_comic_info: bool) {
    let file = File::create(path).expect("create cbz");
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    // Intentionally write pages out of order + OS junk to test natural sorting & filtering.
    zip.start_file("page_10.png", opts).unwrap();
    zip.write_all(&make_png(20, 30, [10, 0, 0, 255])).unwrap();

    zip.start_file("page_2.png", opts).unwrap();
    zip.write_all(&make_png(12, 24, [2, 0, 0, 255])).unwrap();

    zip.start_file("page_1.png", opts).unwrap();
    zip.write_all(&make_png(16, 20, [1, 0, 0, 255])).unwrap();

    zip.start_file("__MACOSX/._page_1.png", opts).unwrap();
    zip.write_all(b"apple-double-junk").unwrap();

    zip.start_file("notes.txt", opts).unwrap();
    zip.write_all(b"not an image").unwrap();

    if include_comic_info {
        zip.start_file("ComicInfo.xml", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo>
  <Title>The Black Swordsman</Title>
  <Series>Berserk</Series>
  <Number>1</Number>
  <Volume>1</Volume>
  <Summary>A lone swordsman hunts apostles.</Summary>
  <Writer>Kentaro Miura</Writer>
  <Penciller>Kentaro Miura</Penciller>
  <Genre>Action, Dark Fantasy, Seinen</Genre>
  <Web>https://anilist.co/manga/30002 https://myanimelist.net/manga/2</Web>
  <Manga>YesAndRightToLeft</Manga>
  <PageCount>3</PageCount>
</ComicInfo>"#,
        )
        .unwrap();
    }

    zip.finish().unwrap();
}

#[test]
fn compute_spreads_modes_cover_offset_and_wide_detection() {
    let p = PageDim::new(800, 1200); // portrait
    let w = PageDim::new(1600, 1200); // landscape wide spread (w > h)

    // Single mode
    let dims = vec![p, p, w, p];
    let single = compute_spreads(&dims, ReadingMode::Single, true);
    assert_eq!(
        single,
        vec![
            Spread {
                left: Some(0),
                right: None
            },
            Spread {
                left: Some(1),
                right: None
            },
            Spread {
                left: Some(2),
                right: None
            },
            Spread {
                left: Some(3),
                right: None
            },
        ]
    );

    // LongStrip mode
    let strip = compute_spreads(&dims, ReadingMode::LongStrip, false);
    assert_eq!(strip, single);

    // DoubleRtl with cover offset & wide page at index 2
    // Page 0: cover solo (right slot)
    // Page 1: portrait, followed by wide page 2 -> must go solo (right slot)
    // Page 2: wide -> full solo (left slot)
    // Page 3 & 4: paired RTL -> left: 4, right: 3
    let dims_rtl = vec![p, p, w, p, p];
    let rtl = compute_spreads(&dims_rtl, ReadingMode::DoubleRtl, true);
    assert_eq!(
        rtl,
        vec![
            Spread {
                left: None,
                right: Some(0)
            },
            Spread {
                left: None,
                right: Some(1)
            },
            Spread {
                left: Some(2),
                right: None
            },
            Spread {
                left: Some(4),
                right: Some(3)
            },
        ]
    );
    assert_eq!(spread_index_for_page(&rtl, 0), Some(0));
    assert_eq!(spread_index_for_page(&rtl, 2), Some(2));
    assert_eq!(spread_index_for_page(&rtl, 3), Some(3));
    assert_eq!(spread_index_for_page(&rtl, 4), Some(3));

    // DoubleLtr without cover offset
    // (0, 1), wide 2 solo, (3, 4), trailing 5 solo
    let dims_ltr = vec![p, p, w, p, p, p];
    let ltr = compute_spreads(&dims_ltr, ReadingMode::DoubleLtr, false);
    assert_eq!(
        ltr,
        vec![
            Spread {
                left: Some(0),
                right: Some(1)
            },
            Spread {
                left: Some(2),
                right: None
            },
            Spread {
                left: Some(3),
                right: Some(4)
            },
            Spread {
                left: Some(5),
                right: None
            },
        ]
    );
}

#[test]
fn natural_cmp_orders_numbers_humanly() {
    let mut names = vec![
        "page_10.jpg",
        "page_2.jpg",
        "page_1.jpg",
        "page_100.jpg",
        "page_02.jpg",
        "Page_3.jpg",
    ];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        names,
        vec![
            "page_1.jpg",
            "page_2.jpg",
            "page_02.jpg",
            "Page_3.jpg",
            "page_10.jpg",
            "page_100.jpg",
        ]
    );
}

#[test]
fn parse_comic_info_extracts_all_fields_and_tracker_links() {
    let xml = "\u{feff}<?xml version=\"1.0\"?>
    <ComicInfo>
      <Title>Departure &amp; Arrival</Title>
      <Series>Vinland Saga</Series>
      <Number>12.5</Number>
      <Volume>2</Volume>
      <Summary>Thorfinn sets sail.</Summary>
      <Writer>Makoto Yukimura</Writer>
      <Penciller>Makoto Yukimura</Penciller>
      <Genre>Action, Adventure, Historical</Genre>
      <Web>https://anilist.co/manga/30642/Vinland-Saga https://myanimelist.net/manga/642</Web>
      <Manga>YesAndRightToLeft</Manga>
      <PageCount>44</PageCount>
    </ComicInfo>";

    let info = parse_comic_info(xml).expect("parse comic info");
    assert_eq!(info.title.as_deref(), Some("Departure & Arrival"));
    assert_eq!(info.series.as_deref(), Some("Vinland Saga"));
    assert_eq!(info.number.as_deref(), Some("12.5"));
    assert_eq!(info.volume, Some(2));
    assert_eq!(info.summary.as_deref(), Some("Thorfinn sets sail."));
    assert_eq!(info.writer.as_deref(), Some("Makoto Yukimura"));
    assert_eq!(info.penciller.as_deref(), Some("Makoto Yukimura"));
    assert_eq!(info.genres, vec!["Action", "Adventure", "Historical"]);
    assert_eq!(info.anilist_id, Some(30642));
    assert_eq!(info.mal_id, Some(642));
    assert_eq!(info.manga_direction.as_deref(), Some("YesAndRightToLeft"));
    assert_eq!(info.page_count, Some(44));
}

#[test]
fn parse_chapter_filename_handles_common_patterns() {
    let p1 = parse_chapter_filename("[ScanGroup] Berserk v01 c012.5.cbz");
    assert_eq!(p1.scanlator.as_deref(), Some("ScanGroup"));
    assert_eq!(p1.series.as_deref(), Some("Berserk"));
    assert_eq!(p1.volume, Some(1));
    assert_eq!(p1.chapter, Some(12.5));

    let p2 = parse_chapter_filename("One Piece - Ch. 42 [Digital] [TCB Scans].cbz");
    assert_eq!(p2.scanlator.as_deref(), Some("TCB Scans"));
    assert_eq!(p2.series.as_deref(), Some("One Piece"));
    assert_eq!(p2.chapter, Some(42.0));

    let p3 = parse_chapter_filename("Chapter 05 - The Battle.cb7");
    assert_eq!(p3.chapter, Some(5.0));
    assert_eq!(p3.title.as_deref(), Some("The Battle"));

    let p4 = parse_chapter_filename("Look Back (One-Shot).cbz");
    assert!(p4.is_oneshot);
}

#[test]
fn folder_archive_reads_pages_in_natural_order_and_comic_info() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("page_10.png"),
        make_png(30, 40, [10, 0, 0, 255]),
    )
    .unwrap();
    fs::write(
        tmp.path().join("page_2.png"),
        make_png(20, 40, [2, 0, 0, 255]),
    )
    .unwrap();
    fs::write(
        tmp.path().join("page_1.png"),
        make_png(10, 40, [1, 0, 0, 255]),
    )
    .unwrap();
    fs::write(tmp.path().join("readme.txt"), b"ignore me").unwrap();
    fs::write(
        tmp.path().join("ComicInfo.xml"),
        "<ComicInfo><Series>FolderTest</Series><Number>3</Number></ComicInfo>",
    )
    .unwrap();

    let arch = FolderArchive::open(tmp.path()).expect("open folder");
    assert_eq!(arch.format(), ArchiveFormat::Folder);
    assert_eq!(arch.page_count(), 3);
    let descs = arch.page_descriptors();
    assert_eq!(
        descs.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
        vec!["page_1.png", "page_2.png", "page_10.png"]
    );
    assert_eq!(
        arch.read_page_dimensions(0).unwrap(),
        Some(PageDim::new(10, 40))
    );
    assert_eq!(
        arch.read_page_dimensions(2).unwrap(),
        Some(PageDim::new(30, 40))
    );

    let ci = arch.comic_info().unwrap().expect("comic info");
    assert_eq!(ci.series.as_deref(), Some("FolderTest"));
    assert_eq!(ci.number.as_deref(), Some("3"));
}

#[test]
fn cbz_archive_and_misnamed_cbr_magic_byte_fallback() {
    let tmp = TempDir::new().unwrap();
    let cbz_path = tmp.path().join("chapter_01.cbz");
    write_sample_cbz(&cbz_path, true);

    assert_eq!(detect_format(&cbz_path).unwrap(), ArchiveFormat::Zip);
    let arch = CbzArchive::open(&cbz_path).expect("open cbz");
    assert_eq!(arch.page_count(), 3);
    let names: Vec<String> = arch
        .page_descriptors()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(names, vec!["page_1.png", "page_2.png", "page_10.png"]);

    let p0 = arch.read_page(0).unwrap();
    assert_eq!(probe_dimensions(&p0), Some(PageDim::new(16, 20)));

    let ci = arch.comic_info().unwrap().expect("comic info");
    assert_eq!(ci.series.as_deref(), Some("Berserk"));
    assert_eq!(ci.anilist_id, Some(30002));
    assert_eq!(ci.mal_id, Some(2));

    // Copy the ZIP bytes to a `.cbr` filename — magic bytes must redirect transparently to CbzArchive!
    let misnamed_cbr = tmp.path().join("misnamed.cbr");
    fs::copy(&cbz_path, &misnamed_cbr).unwrap();
    assert_eq!(detect_format(&misnamed_cbr).unwrap(), ArchiveFormat::Zip);

    let cbr = CbrArchive::open(&misnamed_cbr).expect("misnamed zip .cbr opens via CbzArchive");
    assert_eq!(cbr.format(), ArchiveFormat::Zip);
    assert_eq!(cbr.page_count(), 3);
    assert_eq!(
        probe_dimensions(&cbr.read_page(1).unwrap()),
        Some(PageDim::new(12, 24))
    );

    // Genuine RAR5 header must be detected as ArchiveFormat::Rar.
    let fake_rar = tmp.path().join("real.cbr");
    fs::write(&fake_rar, b"Rar!\x1a\x07\x01\x00corrupt").unwrap();
    assert_eq!(detect_format(&fake_rar).unwrap(), ArchiveFormat::Rar);
    assert!(CbrArchive::open(&fake_rar).is_err());
}

#[test]
fn cb7_archive_pure_rust_lazy_extraction() {
    let tmp = TempDir::new().unwrap();
    let src_dir = tmp.path().join("src");
    fs::create_dir(&src_dir).unwrap();
    fs::write(src_dir.join("02.png"), make_png(14, 18, [0, 255, 0, 255])).unwrap();
    fs::write(src_dir.join("10.png"), make_png(18, 22, [0, 0, 255, 255])).unwrap();
    fs::write(src_dir.join("01.png"), make_png(10, 12, [255, 0, 0, 255])).unwrap();
    fs::write(
        src_dir.join("ComicInfo.xml"),
        "<ComicInfo><Series>SevenZipManga</Series><Volume>4</Volume></ComicInfo>",
    )
    .unwrap();

    let cb7_path = tmp.path().join("chapter.cb7");
    sevenz_rust2::compress_to_path(&src_dir, &cb7_path).expect("compress cb7");

    assert_eq!(detect_format(&cb7_path).unwrap(), ArchiveFormat::SevenZip);
    let arch = open_archive(&cb7_path).expect("open cb7");
    assert_eq!(arch.format(), ArchiveFormat::SevenZip);
    assert_eq!(arch.page_count(), 3);
    assert_eq!(
        arch.page_descriptors()
            .into_iter()
            .map(|d| d.name)
            .collect::<Vec<_>>(),
        vec!["01.png", "02.png", "10.png"]
    );

    // First read triggers lazy decompression to TempDir.
    let bytes = arch.read_page(0).unwrap();
    assert_eq!(probe_dimensions(&bytes), Some(PageDim::new(10, 12)));
    let ci = arch.comic_info().unwrap().expect("cb7 comic info");
    assert_eq!(ci.series.as_deref(), Some("SevenZipManga"));
    assert_eq!(ci.volume, Some(4));

    // Also verify direct Cb7Archive::open works.
    let direct = Cb7Archive::open(&cb7_path).unwrap();
    assert_eq!(direct.page_count(), 3);
}

#[test]
fn pipeline_slices_tall_webtoon_images_at_4096px() {
    // Construct a 16 x 10000 PNG where each vertical band has a distinct pixel color.
    let width = 16u32;
    let height = 10_000u32;
    let mut img = RgbaImage::new(width, height);
    for y in 0..height {
        let color = if y < 4096 {
            Rgba([255, 0, 0, 255])
        } else if y < 8192 {
            Rgba([0, 255, 0, 255])
        } else {
            Rgba([0, 0, 255, 255])
        };
        for x in 0..width {
            img.put_pixel(x, y, color);
        }
    }
    let mut encoded = std::io::Cursor::new(Vec::new());
    img.write_to(&mut encoded, ImageFormat::Png).unwrap();
    let png_bytes = encoded.into_inner();

    assert_eq!(probe_dimensions(&png_bytes), Some(PageDim::new(16, 10_000)));

    let slices = decode_and_slice(&png_bytes, MAX_TEXTURE_DIM).expect("decode and slice");
    assert_eq!(slices.len(), 3);
    assert_eq!((slices[0].width, slices[0].height), (16, 4096));
    assert_eq!((slices[1].width, slices[1].height), (16, 4096));
    assert_eq!((slices[2].width, slices[2].height), (16, 1808));
    assert_eq!(&slices[0].rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&slices[1].rgba[0..4], &[0, 255, 0, 255]);
    assert_eq!(&slices[2].rgba[0..4], &[0, 0, 255, 255]);

    let tiles = decode_to_tiles(&png_bytes, MAX_TEXTURE_DIM).expect("decode to tiles");
    assert_eq!(tiles.len(), 3);
    assert_eq!(tiles[0].y_offset, 0);
    assert_eq!(tiles[1].y_offset, 4096);
    assert_eq!(tiles[2].y_offset, 8192);
}

#[test]
fn page_window_cache_enforces_window_and_deterministic_budget_eviction() {
    let planner = PrefetchPlanner::default();
    assert_eq!(planner.window(5, 20), Some(3..=9));
    assert_eq!(planner.ordered_targets(5, 20), vec![5, 6, 7, 8, 9, 4, 3]);

    // Each fake decoded page is 100 bytes; budget holds 3 pages (300 bytes).
    let make_slice = || {
        vec![DecodedPage {
            width: 5,
            height: 5,
            rgba: vec![0u8; 100],
        }]
    };

    let mut cache = PageWindowCache::new(300);
    cache.set_current_page(5, 20);

    // Insert pages 3, 4, 5 (fits within 300 bytes).
    assert!(cache.insert(3, make_slice()).is_empty());
    assert!(cache.insert(4, make_slice()).is_empty());
    assert!(cache.insert(5, make_slice()).is_empty());
    assert_eq!(cache.used_bytes(), 300);

    // Insert page 6 (ahead, distance 1): must evict page 3 (behind, distance 2).
    let evicted = cache.insert(6, make_slice());
    assert_eq!(evicted, vec![3]);
    assert!(!cache.contains(3));
    assert!(cache.contains(4));
    assert!(cache.contains(5));
    assert!(cache.contains(6));

    // Insert page 7 (ahead, distance 2): page 4 (behind, distance 1) vs page 6 (ahead, distance 1)
    // Behind page 4 is evicted before ahead page 6 at equal distance.
    let evicted = cache.insert(7, make_slice());
    assert_eq!(evicted, vec![4]);
    assert!(cache.contains(5));
    assert!(cache.contains(6));
    assert!(cache.contains(7));

    // Advancing current page to 12 evicts 5, 6, 7 because active window is now 10..=16.
    let window_evicted = cache.set_current_page(12, 20);
    assert_eq!(window_evicted, vec![5, 6, 7]);
    assert!(cache.is_empty());
    assert_eq!(cache.used_bytes(), 0);
}

#[tokio::test]
async fn local_source_scans_series_chapters_and_pages() {
    let tmp = TempDir::new().unwrap();
    let series_dir = tmp.path().join("Berserk");
    fs::create_dir(&series_dir).unwrap();
    fs::write(
        series_dir.join("cover.png"),
        make_png(64, 96, [9, 9, 9, 255]),
    )
    .unwrap();
    write_sample_cbz(&series_dir.join("Berserk v01 c001.cbz"), true);

    let ch2_dir = series_dir.join("Ch. 02 - Brand");
    fs::create_dir(&ch2_dir).unwrap();
    fs::write(ch2_dir.join("001.png"), make_png(20, 30, [50, 50, 50, 255])).unwrap();

    // Standalone archive directly inside root
    write_sample_cbz(&tmp.path().join("Oneshot Story.cbz"), false);

    let source =
        LocalSource::new(SourceConfig::local("local-1", "My Library", tmp.path())).unwrap();
    let library = source.list_library().await.unwrap();
    assert_eq!(library.len(), 2);

    let berserk = library.iter().find(|s| s.id == "Berserk").unwrap();
    assert_eq!(berserk.title, "Berserk");
    assert!(berserk.cover_path.is_some());

    let search = source.search("berserk", 0).await.unwrap();
    assert_eq!(search.len(), 1);

    let detail = source.series_detail("Berserk").await.unwrap();
    assert_eq!(detail.anilist_id, Some(30002));
    assert_eq!(detail.mal_id, Some(2));
    assert_eq!(detail.authors, vec!["Kentaro Miura"]);

    let chapters = source.list_chapters("Berserk").await.unwrap();
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].chapter_number, Some(1.0));
    assert_eq!(chapters[0].page_count, Some(3));
    assert_eq!(chapters[1].chapter_number, Some(2.0));
    assert_eq!(chapters[1].page_count, Some(1));

    let pages = source.list_pages("Berserk", &chapters[0].id).await.unwrap();
    assert_eq!(pages.len(), 3);
    let data = source
        .fetch_page("Berserk", &chapters[0].id, &pages[0])
        .await
        .unwrap();
    assert_eq!(probe_dimensions(&data.bytes), Some(PageDim::new(16, 20)));
}
