use super::*;

const BG: Rgba<u8> = Rgba([240, 240, 240, 255]);
const INK: Rgba<u8> = Rgba([20, 20, 20, 255]);

fn canvas(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_pixel(w, h, BG)
}

fn draw(img: &mut RgbaImage, [x, y, w, h]: [u32; 4]) {
    for py in y..y + h {
        for px in x..x + w {
            img.put_pixel(px, py, INK);
        }
    }
}

fn line(text: &str, rect: [i32; 4], kind: LineKind) -> ScreenLine {
    ScreenLine {
        text: text.into(),
        rect,
        kind,
    }
}

#[test]
fn lines_move_into_capture_pixels_and_fit_to_the_drawn_text() {
    let mut img = canvas(200, 100);
    draw(&mut img, [30, 22, 60, 12]);
    // Reported 4 px around the text, at screen (1000, 500) + capture offset.
    let got = known_lines(
        &img,
        (1000, 500),
        &[line("Hello", [1026, 518, 70, 20], LineKind::Line)],
    );
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].line.text, "Hello");
    assert_eq!(got[0].line.bbox, [30.0, 22.0, 60.0, 12.0]);
    assert_eq!(got[0].line.confidence, 1.0);
    assert_eq!(got[0].reported, [26, 18, 70, 20]);
}

#[test]
fn a_line_with_nothing_drawn_or_outside_the_capture_is_dropped() {
    let img = canvas(200, 100);
    let got = known_lines(
        &img,
        (0, 0),
        &[
            line("hidden", [10, 10, 80, 20], LineKind::Line),
            line("elsewhere", [500, 500, 80, 20], LineKind::Line),
            line("   ", [10, 10, 80, 20], LineKind::Line),
        ],
    );
    assert!(got.is_empty());
}

#[test]
fn a_line_the_capture_edge_cuts_is_left_to_ocr() {
    let mut img = canvas(200, 40);
    draw(&mut img, [10, 10, 100, 14]);
    // The second row of this label lies below the capture.
    let got = known_lines(
        &img,
        (0, 0),
        &[line(
            "first row second row",
            [5, 5, 150, 50],
            LineKind::Label,
        )],
    );
    assert!(got.is_empty(), "{got:?}");
    // Padding a little past the edge still counts as inside.
    let got = known_lines(
        &img,
        (0, 0),
        &[line("whole", [5, 5, 150, 36], LineKind::Line)],
    );
    assert_eq!(got.len(), 1);
}

#[test]
fn a_label_cut_short_by_its_application_is_left_to_ocr() {
    let mut img = canvas(300, 40);
    // "A long file na…": 60 px drawn for a much longer name.
    draw(&mut img, [10, 10, 60, 14]);
    let got = known_lines(
        &img,
        (0, 0),
        &[line(
            "A long file name that does not fit the column.txt",
            [5, 5, 80, 24],
            LineKind::Label,
        )],
    );
    assert!(got.is_empty(), "{got:?}");
    let got = known_lines(
        &img,
        (0, 0),
        &[line("Report.txt", [5, 5, 80, 24], LineKind::Label)],
    );
    assert_eq!(got.len(), 1);
    let got = known_lines(
        &img,
        (0, 0),
        &[line("設定画面", [5, 5, 80, 24], LineKind::Label)],
    );
    assert_eq!(got.len(), 1);
}

#[test]
fn a_label_wrapped_without_line_breaks_is_left_to_ocr() {
    let mut img = canvas(300, 120);
    draw(&mut img, [10, 10, 200, 14]);
    draw(&mut img, [10, 32, 120, 14]);
    // Which words lie on which row cannot be told from the name.
    let got = known_lines(
        &img,
        (0, 0),
        &[line(
            "The quick brown fox jumps over the dog",
            [5, 5, 260, 50],
            LineKind::Label,
        )],
    );
    assert!(got.is_empty(), "{got:?}");
    // With one line break per row, each row gets its line.
    let got = known_lines(
        &img,
        (0, 0),
        &[line(
            "The quick brown fox\njumps over",
            [5, 5, 260, 50],
            LineKind::Label,
        )],
    );
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].line.text, "The quick brown fox");
    assert_eq!(got[0].line.bbox, [10.0, 10.0, 200.0, 14.0]);
    assert_eq!(got[1].line.text, "jumps over");
    assert_eq!(got[1].line.bbox, [10.0, 32.0, 120.0, 14.0]);
}

#[test]
fn an_accent_above_a_row_is_not_a_row_of_its_own() {
    let mut img = canvas(200, 60);
    draw(&mut img, [12, 8, 4, 2]); // accent
    draw(&mut img, [10, 12, 80, 14]);
    let got = known_lines(
        &img,
        (0, 0),
        &[line("Été", [0, 0, 200, 40], LineKind::Label)],
    );
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].line.bbox, [10.0, 8.0, 80.0, 18.0]);
}

#[test]
fn the_strokes_of_one_row_are_not_rows() {
    // 二: two strokes with a wide gap, one row of text.
    let mut img = canvas(100, 60);
    draw(&mut img, [10, 10, 30, 4]);
    draw(&mut img, [8, 36, 34, 4]);
    let got = known_lines(&img, (0, 0), &[line("二", [0, 0, 60, 50], LineKind::Label)]);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].line.bbox, [8.0, 10.0, 34.0, 30.0]);
}

#[test]
fn explicit_lines_count_only_non_empty_ones() {
    assert_eq!(
        explicit_lines("first line\n\n second ", 2),
        Some(vec!["first line".to_string(), "second".to_string()])
    );
    assert_eq!(explicit_lines("日本語の文章を二行へ", 2), None);
}

#[test]
fn mask_paints_known_text_over_in_its_background() {
    let mut img = canvas(100, 50);
    draw(&mut img, [20, 20, 30, 10]);
    let known = vec![OcrLine {
        text: "x".into(),
        bbox: [20.0, 20.0, 30.0, 10.0],
        confidence: 1.0,
    }];
    let masked = mask(&DynamicImage::ImageRgba8(img), &known).to_rgba8();
    assert!(masked.pixels().all(|p| *p == BG));
}

#[test]
fn ocr_lines_over_known_text_are_dropped_others_merge_in_reading_order() {
    let known = vec![OcrLine {
        text: "known".into(),
        bbox: [10.0, 50.0, 100.0, 20.0],
        confidence: 1.0,
    }];
    let ocr = vec![
        OcrLine {
            text: "again".into(),
            bbox: [12.0, 52.0, 90.0, 16.0],
            confidence: 0.9,
        },
        OcrLine {
            text: "picture".into(),
            bbox: [10.0, 10.0, 60.0, 16.0],
            confidence: 0.9,
        },
    ];
    let merged = merge(&known, outside(ocr, &known));
    let texts: Vec<_> = merged.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["picture", "known"]);
}

fn known_line(text: &str, bbox: [u32; 4], reported: [u32; 4]) -> KnownLine {
    KnownLine {
        line: OcrLine {
            text: text.into(),
            bbox: bbox.map(|v| v as f32),
            confidence: 1.0,
        },
        reported,
    }
}

/// The second line grew past its drawn box after the first capture
/// (`Hello` → `Hello!`): its reported rect shows the change.
#[test]
fn lines_that_changed_between_two_captures_are_dropped() {
    let mut before = canvas(200, 60);
    draw(&mut before, [10, 10, 50, 12]);
    draw(&mut before, [10, 34, 50, 12]);
    let mut after = before.clone();
    draw(&mut after, [70, 34, 20, 12]); // beyond the drawn box
    let known = vec![
        known_line("same", [10, 10, 50, 12], [6, 6, 120, 20]),
        known_line("grew", [10, 34, 50, 12], [6, 30, 120, 20]),
    ];
    let kept = still(&before, &after, known.clone());
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].text, "same");
    assert!(still(&before, &canvas(100, 60), known).is_empty());
}

/// Counts the reads that reach it and answers with `lines`, or with
/// `None` (the user busy) when `busy`.
struct Counting {
    lines: Vec<ScreenLine>,
    busy: bool,
    asked: std::sync::atomic::AtomicUsize,
}

impl Counting {
    fn new(lines: Vec<ScreenLine>, busy: bool) -> Self {
        Self {
            lines,
            busy,
            asked: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl ScreenText for &Counting {
    fn read(&self, _area: GlobalRect, _see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        self.asked
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (!self.busy).then(|| self.lines.clone())
    }
}

fn area(x: i32) -> GlobalRect {
    GlobalRect {
        x,
        y: 0,
        w: 400,
        h: 300,
    }
}

#[test]
fn an_area_that_reported_nothing_is_not_asked_again_at_once() {
    let source = Counting::new(Vec::new(), false);
    let backoff = Backoff::new(&source);
    assert_eq!(backoff.read(area(0), &[]), Some(Vec::new()));
    assert_eq!(backoff.read(area(0), &[]), None, "left to OCR");
    assert_eq!(source.asked(), 1);
    // Another area (the window moved) is asked.
    assert_eq!(backoff.read(area(50), &[]), Some(Vec::new()));
    assert_eq!(source.asked(), 2);
}

#[test]
fn an_area_that_reports_text_is_asked_every_time() {
    let line = ScreenLine {
        text: "Hello".into(),
        rect: [0, 0, 40, 12],
        kind: LineKind::Line,
    };
    let source = Counting::new(vec![line.clone()], false);
    let backoff = Backoff::new(&source);
    for _ in 0..3 {
        assert_eq!(backoff.read(area(0), &[]), Some(vec![line.clone()]));
    }
    assert_eq!(source.asked(), 3);
}

#[test]
fn a_read_not_asked_while_the_user_is_busy_does_not_pause_the_area() {
    let source = Counting::new(Vec::new(), true);
    let backoff = Backoff::new(&source);
    assert_eq!(backoff.read(area(0), &[]), None);
    assert_eq!(backoff.read(area(0), &[]), None);
    assert_eq!(source.asked(), 2);
}

#[test]
fn the_pause_doubles_up_to_its_longest() {
    let pauses: Vec<u64> = (1..=6)
        .map(|n| Backoff::<Nothing>::pause(n).as_secs())
        .collect();
    assert_eq!(pauses, vec![2, 4, 8, 16, 30, 30]);
}

struct Reports(Vec<ScreenLine>);

impl ScreenText for Reports {
    fn read(&self, _area: GlobalRect, _see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        Some(self.0.clone())
    }
}

/// Wait until no read of `area` is under way.
fn settled(ahead: &Ahead, area: GlobalRect) {
    let key = (area.x, area.y, area.w, area.h);
    let until = Instant::now() + Duration::from_secs(5);
    while ahead.areas.lock().get(&key).is_some_and(|s| s.reading) {
        assert!(Instant::now() < until, "read never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hello_page() -> (Ahead, RgbaImage) {
    let mut img = RgbaImage::from_pixel(400, 300, BG);
    draw(&mut img, [30, 22, 60, 12]);
    let ahead = Ahead::new(Arc::new(Reports(vec![line(
        "Hello",
        [26, 18, 70, 20],
        LineKind::Line,
    )])));
    (ahead, img)
}

#[test]
fn a_capture_takes_the_text_read_for_the_one_before() {
    let (ahead, img) = hello_page();
    assert!(
        ahead.take(area(0), &[], &img).is_empty(),
        "nothing read yet"
    );
    settled(&ahead, area(0));
    let got = ahead.take(area(0), &[], &img);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "Hello");
    assert_eq!(got[0].bbox, [30.0, 22.0, 60.0, 12.0]);
}

#[test]
fn text_whose_pixels_changed_since_its_read_is_left_to_ocr() {
    let (ahead, img) = hello_page();
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    let mut scrolled = img.clone();
    // Text added after the read, inside the reported rect.
    draw(&mut scrolled, [91, 22, 4, 12]);
    assert!(ahead.take(area(0), &[], &scrolled).is_empty());
}

#[test]
fn an_answer_belongs_to_its_area() {
    let (ahead, img) = hello_page();
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    assert!(ahead.take(area(50), &[], &img).is_empty());
}

#[test]
fn a_capture_read_once_waits_for_the_text() {
    let (ahead, img) = hello_page();
    let got = ahead.read_now(area(0), &[], &img);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].line.text, "Hello");
}

/// A [`Counting`] that an [`Ahead`] can own.
struct Shared(Arc<Counting>);

impl ScreenText for Shared {
    fn read(&self, area: GlobalRect, see_through: &[isize]) -> Option<Vec<ScreenLine>> {
        (&*self.0).read(area, see_through)
    }
}

fn counted_page(busy: bool) -> (Ahead, Arc<Counting>, RgbaImage) {
    let mut img = RgbaImage::from_pixel(400, 300, BG);
    draw(&mut img, [30, 22, 60, 12]);
    let source = Arc::new(Counting::new(
        vec![line("Hello", [26, 18, 70, 20], LineKind::Line)],
        busy,
    ));
    let ahead = Ahead::new(Arc::new(Shared(Arc::clone(&source))));
    (ahead, source, img)
}

#[test]
fn a_still_picture_is_not_asked_again_and_keeps_its_text() {
    let (ahead, source, img) = counted_page(false);
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    for _ in 0..3 {
        let got = ahead.take(area(0), &[], &img);
        settled(&ahead, area(0));
        assert_eq!(got.len(), 1, "the last answer stays in use");
        assert_eq!(got[0].text, "Hello");
    }
    assert_eq!(source.asked(), 1);
}

#[test]
fn a_still_picture_is_asked_again_after_a_while() {
    let (mut ahead, source, img) = counted_page(false);
    ahead.same_picture = Duration::from_millis(30);
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    assert_eq!(source.asked(), 1, "not at once");
    std::thread::sleep(Duration::from_millis(40));
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    assert_eq!(
        source.asked(),
        2,
        "an answer may be short of the picture (cut by the time budget)"
    );
}

#[test]
fn a_changed_picture_is_asked_again() {
    let (ahead, source, img) = counted_page(false);
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    let mut changed = img.clone();
    draw(&mut changed, [30, 200, 60, 12]);
    ahead.take(area(0), &[], &changed);
    settled(&ahead, area(0));
    assert_eq!(source.asked(), 2);
}

#[test]
fn a_picture_not_asked_about_is_asked_again() {
    let (ahead, source, img) = counted_page(true);
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    assert_eq!(
        source.asked(),
        2,
        "the user was busy: the same picture is asked again"
    );
}

#[test]
fn a_picture_that_got_no_text_is_asked_again() {
    let mut img = RgbaImage::from_pixel(400, 300, BG);
    draw(&mut img, [30, 22, 60, 12]);
    let source = Arc::new(Counting::new(Vec::new(), false));
    let ahead = Ahead::new(Arc::new(Shared(Arc::clone(&source))));
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    ahead.take(area(0), &[], &img);
    settled(&ahead, area(0));
    assert_eq!(
        source.asked(),
        2,
        "a browser answers nothing while it builds its page tree"
    );
}

#[test]
fn a_slow_application_is_paused_longer_each_time_and_freed_when_fast() {
    let mut apps = SlowApps::new();
    let t = Instant::now();
    assert!(!apps.paused(7, t));
    apps.record(7, true, t);
    assert!(apps.paused(7, t + Duration::from_secs(1)));
    assert!(!apps.paused(7, t + Duration::from_secs(2)));
    assert!(!apps.paused(8, t), "other applications are asked");
    apps.record(7, true, t);
    assert!(
        apps.paused(7, t + Duration::from_secs(3)),
        "4 s the second time"
    );
    apps.record(7, false, t);
    assert!(!apps.paused(7, t));
}

#[test]
fn the_slow_pause_doubles_up_to_a_minute() {
    let pauses: Vec<u64> = (1..=7).map(|n| SlowApps::pause(n).as_secs()).collect();
    assert_eq!(pauses, vec![2, 4, 8, 16, 32, 60, 60]);
}

#[test]
fn pieces_of_a_row_join_into_one_line() {
    let mut lines = vec![
        line("Read ", [10, 10, 40, 16], LineKind::Line),
        line("more", [50, 10, 30, 16], LineKind::Line),
        line("here", [84, 11, 30, 16], LineKind::Line),
        line("Next row", [10, 30, 60, 16], LineKind::Line),
    ];
    join_row_pieces(&mut lines, 0);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0].text, "Read more here",
        "a space where the gap shows one"
    );
    assert_eq!(lines[0].rect, [10, 10, 104, 17]);
    assert_eq!(lines[1].text, "Next row");
}

#[test]
fn cells_far_apart_and_lines_before_from_stay_apart() {
    let mut lines = vec![
        line("Earlier", [0, 10, 9, 16], LineKind::Line),
        line("Name", [10, 10, 40, 16], LineKind::Line),
        line("Value", [80, 10, 40, 16], LineKind::Line),
        line("日本", [130, 10, 32, 16], LineKind::Line),
        line("語", [163, 10, 16, 16], LineKind::Line),
    ];
    join_row_pieces(&mut lines, 1);
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, vec!["Earlier", "Name", "Value", "日本語"]);
}
