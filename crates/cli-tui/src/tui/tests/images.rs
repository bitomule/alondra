//! Images in the TUI, the suite of the component `tui-images`: what is drawn, where, and the line
//! that stands for it.
use super::screens::card_screen;
use super::*;
use crate::i18n::Lang;
use alondra_view_model as views;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui_image::picker::ProtocolType;
use serde_json::json;

const PLACEHOLDER: char = '\u{10EEEE}';

fn route(n: u32) -> String {
    format!("/files?path=files/images/{n:064x}.png")
}

fn image(n: u32, alt: &str) -> String {
    format!("![{alt}]({})", route(n))
}

fn card_with(body: &str) -> views::View {
    let mut value = super::parity::view_fixture("card-question.json");
    let card = &mut value["sections"][0]["items"][0];
    card["body"] = json!({"text": body, "truncated": false, "commentable": true});
    card["attachments"] = json!([]);
    serde_json::from_value(value).unwrap()
}

fn inbox(body: &str, protocol: ProtocolType, lang: Lang) -> App {
    let mut app = card_screen(card_with(body), lang);
    app.pictures.picker.as_mut().unwrap().set_protocol_type(protocol);
    app
}

fn reader(body: &str, protocol: ProtocolType, lang: Lang) -> App {
    let mut app = inbox(body, protocol, lang);
    app.open_reader();
    app
}

fn arrive(app: &mut App, n: u32, width: u32, height: u32) {
    let load = app.pictures.loader();
    app.on_msg(Msg::File { route: route(n), result: Ok(load(files::png(width, height))) });
}

fn frame(app: &mut App, width: u16, height: u16) -> Buffer {
    let backend = ratatui::backend::TestBackend::new(width, height);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn text(buffer: &Buffer) -> String {
    (0..buffer.area.height)
        .map(|y| {
            let (mut line, mut x) = (String::new(), 0);
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                x += md::str_width(symbol).clamp(1, 2) as u16;
            }
            line.trim_end().to_owned() + "\n"
        })
        .collect()
}

/// The screen as a reader sees it: a wide glyph's second cell is not a space of its own.
fn screen(app: &mut App, width: u16, height: u16) -> String {
    text(&frame(app, width, height))
}

/// The rectangles of cells that show Kitty graphics, top to bottom, left to right.
fn drawn(buffer: &Buffer) -> Vec<Rect> {
    let shows = |x: u16, y: u16| buffer[(x, y)].symbol().contains(PLACEHOLDER);
    let mut out: Vec<Rect> = vec![];
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            if !shows(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < buffer.area.width && shows(x, y) {
                x += 1;
            }
            match out.iter_mut().find(|r| r.x == start && r.width == x - start && r.bottom() == y) {
                Some(rect) => rect.height += 1,
                None => out.push(Rect::new(start, y, x - start, 1)),
            }
        }
    }
    out
}

fn row_of(buffer: &Buffer, needle: &str) -> u16 {
    text(buffer).lines().position(|line| line.contains(needle)).unwrap_or_else(|| panic!("no «{needle}» in\n{}", text(buffer))) as u16
}

fn press(app: &mut App, key: char) {
    app.on_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
}

// spec: tui-images/inline/detail-pane-draws-it
#[test]
fn the_detail_pane_draws_an_image_of_the_cards_text_where_it_is_written() {
    let body = format!("Before it.\n\n{}\n\nAfter it.", image(1, "Pantalla principal"));
    let mut app = inbox(&body, ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 200, 60);
    arrive(&mut app, 1, 640, 400);
    let buffer = frame(&mut app, 200, 60);
    assert!(text(&buffer).contains("\u{1b}_G") || buffer.content.iter().any(|cell| cell.symbol().contains("\u{1b}_G")));
    let rects = drawn(&buffer);
    assert_eq!(rects.len(), 1, "{}", text(&buffer));
    assert_eq!((rects[0].width, rects[0].height), (64, 20));
    assert!(row_of(&buffer, "Before it.") < rects[0].y);
    assert_eq!(row_of(&buffer, "After it."), rects[0].bottom(), "the text starts on the row below it");
}

// spec: tui-images/inline/reader-draws-it
#[test]
fn the_reader_draws_an_image_of_the_cards_text_in_kitty_and_iterm2() {
    for (protocol, graphics) in [(ProtocolType::Kitty, "\u{1b}_G"), (ProtocolType::Iterm2, "]1337;File=")] {
        let body = format!("Before it.\n\n{}\n\nAfter it.", image(1, "shot"));
        let mut app = reader(&body, protocol, Lang::En);
        frame(&mut app, 120, 50);
        arrive(&mut app, 1, 200, 100);
        let buffer = frame(&mut app, 120, 50);
        let at = (0..buffer.area.height).find(|&y| (0..buffer.area.width).any(|x| buffer[(x, y)].symbol().contains(graphics)))
            .unwrap_or_else(|| panic!("{protocol:?} sends nothing:\n{}", text(&buffer)));
        assert!(row_of(&buffer, "Before it.") < at && at < row_of(&buffer, "After it."), "{protocol:?}");
    }
}

// spec: tui-images/inline/size-in-the-pane
#[test]
fn an_image_keeps_its_proportions_inside_the_pane() {
    for (pixels, width, cells) in [((200, 100), 100, (20, 5)), ((2000, 400), 100, (100, 10)), ((1170, 2532), 100, (19, 20))] {
        let mut pictures = pictures::Pictures::new(Some(ratatui_image::picker::Picker::halfblocks()));
        pictures.picker.as_mut().unwrap().set_protocol_type(ProtocolType::Kitty);
        // A terminal wider than the pane, so the pane alone decides the size.
        pictures.begin_frame(300);
        let load = pictures.loader();
        let files::FileBody::Image { image: kept, pixels: own } = load(files::png(pixels.0, pixels.1)) else { panic!() };
        pictures.arrived(&route(1), kept, own);
        let mut blocks = md::parse(&image(1, "shot"));
        pictures.arrange(&mut blocks, width, pictures::Host::Detail);
        let md::Kind::Image { shown: md::Shown::Sized { cols, rows }, .. } = blocks[0].kind else { panic!("{:?}", blocks[0].kind) };
        assert_eq!((cols, rows), cells, "{pixels:?}");
    }
}

// spec: tui-images/inline/loading
#[test]
fn an_image_still_downloading_says_so_in_its_place() {
    let mut app = inbox(&image(1, "Pantalla principal"), ProtocolType::Kitty, Lang::Es);
    let buffer = frame(&mut app, 200, 50);
    assert!(text(&buffer).contains("📷 Pantalla principal · Cargando…"), "{}", text(&buffer));
    let at = row_of(&buffer, "Cargando…");
    arrive(&mut app, 1, 200, 100);
    let buffer = frame(&mut app, 200, 50);
    assert_eq!(drawn(&buffer).first().map(|r| r.y), Some(at), "{}", text(&buffer));
}

// spec: tui-images/inline/cannot-load
#[test]
fn an_image_that_cannot_be_fetched_says_why() {
    let mut app = reader(&image(1, "Pantalla principal"), ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 120, 40);
    app.on_msg(Msg::File { route: route(1), result: Err("not found".into()) });
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("📷 Pantalla principal · No he podido cargarla: not found"), "{shown}");
}

// spec: tui-images/inline/cut-by-the-scroll
#[test]
fn an_image_the_scroll_cuts_says_where_it_is() {
    let tail = (0..40).map(|n| format!("Line {n}.")).collect::<Vec<_>>().join("\n\n");
    let mut app = reader(&format!("{}\n\n{tail}", image(1, "shot")), ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 120, 30);
    arrive(&mut app, 1, 640, 400);
    frame(&mut app, 120, 30);
    let reader = app.reader.as_mut().unwrap();
    let at = reader.blocks.iter().position(|block| matches!(block.kind, md::Kind::Image { .. })).unwrap();
    let top = reader.ranges[at].0;
    reader.cursor = at + 3;
    reader.scroll = top + 5;
    let buffer = frame(&mut app, 120, 30);
    assert_eq!(app.reader.as_ref().unwrap().scroll, top + 5);
    assert!(drawn(&buffer).is_empty() && !buffer.content.iter().any(|cell| cell.symbol().contains("\u{1b}_G")), "{}", text(&buffer));
    assert!(text(&buffer).contains("↕ desplázate para ver la imagen entera"), "{}", text(&buffer));
}

fn table(header: &str, rows: &[&str]) -> String {
    let columns = header.matches('|').count() + 1;
    let rule = vec!["---"; columns].join(" | ");
    let mut out = format!("| {header} |\n| {rule} |\n");
    for row in rows {
        out.push_str(&format!("| {row} |\n"));
    }
    out
}

fn screenshots() -> String {
    table("Idioma | Claro | Oscuro", &[
        &format!("es | {} | {}", image(1, "es-claro.png"), image(2, "es-oscuro.png")),
        &format!("en | {} | {}", image(3, "en-claro.png"), image(4, "en-oscuro.png")),
    ])
}

fn arrive_screenshots(app: &mut App) {
    for n in 1..=4 {
        arrive(app, n, 1170, 2532);
    }
}

/// Two rows of two images, each under its caption and beside its row's label.
fn assert_grid(buffer: &Buffer) {
    let screen = text(buffer);
    let captions = row_of(buffer, "Claro");
    let line = screen.lines().nth(usize::from(captions)).unwrap().to_owned();
    assert!(line.contains("Oscuro"), "one row reads both captions:\n{screen}");
    let rects = drawn(buffer);
    assert_eq!(rects.len(), 4, "{screen}");
    assert!(rects[0].y == rects[1].y && rects[2].y == rects[3].y && rects[2].y > rects[0].bottom() - 1, "{rects:?}");
    assert!(rects[0].x < rects[1].x && rects[0].x == rects[2].x && rects[1].x == rects[3].x, "{rects:?}");
    assert!(rects.iter().all(|r| r.height <= 20 && r.width <= rects[1].x - rects[0].x), "{rects:?}");
    let column = |word: &str| md::str_width(line.split(word).next().unwrap()) as u16;
    assert_eq!((column("Claro"), column("Oscuro")), (rects[0].x, rects[1].x), "{screen}");
    for (rect, label) in [(rects[0], "es"), (rects[2], "en")] {
        let beside: String = (0..rect.x).map(|x| buffer[(x, rect.y)].symbol()).collect();
        assert!(beside.trim_end().ends_with(label), "the row starts with {label}: {beside:?}\n{screen}");
    }
}

// spec: tui-images/grid/screenshots-table-is-a-grid
#[test]
fn light_and_dark_by_language_is_drawn_as_a_grid() {
    let mut app = inbox(&screenshots(), ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 180, 70);
    arrive_screenshots(&mut app);
    assert_grid(&frame(&mut app, 180, 70));
}

// spec: tui-images/grid/grid-in-the-reader
#[test]
fn the_reader_draws_the_same_grid() {
    let mut app = reader(&screenshots(), ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 120, 60);
    arrive_screenshots(&mut app);
    assert_grid(&frame(&mut app, 120, 60));
}

// spec: tui-images/grid/empty-cell
#[test]
fn a_missing_screenshot_leaves_its_cell_empty() {
    let body = table("Idioma | Claro | Oscuro", &[&format!("en | {} | ", image(1, "en-claro.png"))]);
    let mut app = inbox(&body, ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 180, 50);
    arrive(&mut app, 1, 200, 100);
    let buffer = frame(&mut app, 180, 50);
    let rects = drawn(&buffer);
    assert_eq!(rects.len(), 1, "{}", text(&buffer));
    let captions = text(&buffer).lines().nth(usize::from(row_of(&buffer, "Oscuro"))).unwrap().to_owned();
    let dark = captions.split("Oscuro").next().unwrap().chars().count() as u16;
    assert!(rects[0].right() <= dark);
    for y in rects[0].y..rects[0].bottom() {
        let right: String = (dark..dark + 10).map(|x| buffer[(x, y)].symbol()).collect();
        assert!(right.trim().is_empty(), "{right:?}");
    }
}

// spec: tui-images/grid/text-table-stays-a-table
#[test]
fn a_table_that_also_holds_text_stays_a_table_of_text() {
    let body = table("Idioma | Estado", &["es | ok", &format!("en | {}", image(1, "en.png"))]);
    let mut app = inbox(&body, ProtocolType::Kitty, Lang::Es);
    frame(&mut app, 180, 50);
    arrive(&mut app, 1, 200, 100);
    let buffer = frame(&mut app, 180, 50);
    let screen = text(&buffer);
    assert!(screen.contains("es     │ ok") && screen.contains("en     │ 📷 en.png"), "{screen}");
    assert!(drawn(&buffer).is_empty() && !buffer.content.iter().any(|cell| cell.symbol().contains("\u{1b}_G")), "{screen}");
}

// spec: tui-images/without-graphics/detail-line
#[test]
fn without_graphics_the_detail_pane_says_how_to_see_the_image() {
    for (lang, line) in [
        (Lang::Es, "📷 Pantalla principal · Imagen · o abre la tarjeta para verla"),
        (Lang::En, "📷 Pantalla principal · Image · o opens the card to see it"),
    ] {
        let mut app = inbox(&image(1, "Pantalla principal"), ProtocolType::Halfblocks, lang);
        let shown = screen(&mut app, 200, 50);
        assert!(shown.contains(line), "{shown}");
        assert!(!shown.contains('▀') && !shown.contains('▄'), "{shown}");
        assert!(!app.loading.contains(&route(1)), "a line downloads nothing");
    }
}

// spec: tui-images/without-graphics/unnamed-image
#[test]
fn an_image_without_alt_text_is_named_by_what_it_is() {
    let mut app = inbox(&image(1, ""), ProtocolType::Halfblocks, Lang::Es);
    let shown = screen(&mut app, 200, 50);
    assert!(shown.contains("📷 imagen · Imagen · o abre la tarjeta para verla"), "{shown}");
}

// spec: tui-images/without-graphics/reader-line-opens-it
#[test]
fn in_the_reader_without_graphics_v_on_the_images_line_opens_it() {
    let mut app = reader(&image(1, "Pantalla principal"), ProtocolType::Halfblocks, Lang::Es);
    screen(&mut app, 120, 40);
    let reader = app.reader.as_mut().unwrap();
    reader.cursor = reader.blocks.iter().position(|block| block.targets.iter().any(|t| t.url == route(1))).unwrap();
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("📷 Pantalla principal · Imagen · v la abre en Vista Previa"), "{shown}");
    let spawned = app.spawned.borrow().len();
    press(&mut app, 'v');
    assert_eq!(app.spawned.borrow().len(), spawned + 1);
    assert!(app.flash.as_ref().is_some_and(|flash| flash.text.contains("Pantalla principal")));
}

// spec: tui-images/without-graphics/table-opens-each-image
#[test]
fn without_graphics_a_screenshots_table_numbers_its_images_to_open_each() {
    let mut app = reader(&screenshots(), ProtocolType::Halfblocks, Lang::Es);
    screen(&mut app, 120, 40);
    let reader = app.reader.as_mut().unwrap();
    reader.cursor = reader.blocks.iter().position(|block| block.targets.len() == 4).unwrap();
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("📷 es-claro.png") && shown.contains("│"), "{shown}");
    for numbered in ["1 📷 es-claro.png", "2 📷 es-oscuro.png", "3 📷 en-claro.png", "4 📷 en-oscuro.png"] {
        assert!(shown.contains(numbered), "{numbered}:\n{shown}");
    }
    let spawned = app.spawned.borrow().len();
    press(&mut app, '3');
    assert_eq!(app.spawned.borrow().len(), spawned + 1, "3 opens an image");
    assert!(app.flash.as_ref().is_some_and(|flash| flash.text.contains("en-claro.png")), "{:?}", app.flash.as_ref().map(|f| &f.text));
}

fn two_images(card: u32) -> String {
    format!("{}\n\n{}", image(card * 10, "a"), image(card * 10 + 1, "b"))
}

// spec: tui-images/keeping/only-the-shown-card
#[test]
fn only_the_selected_cards_images_are_fetched() {
    let mut app = inbox(&two_images(3), ProtocolType::Kitty, Lang::En);
    assert!(app.inbox_keys().len() > 1, "an Inbox of several cards");
    frame(&mut app, 180, 50);
    assert_eq!(app.loading.iter().cloned().collect::<std::collections::BTreeSet<_>>(), [route(30), route(31)].into());
}

// spec: tui-images/keeping/fetched-once
#[test]
fn showing_an_image_again_does_not_fetch_it_again() {
    let body = (1..=4).map(|n| image(n, "shot")).collect::<Vec<_>>().join("\n\n");
    let mut app = inbox(&body, ProtocolType::Kitty, Lang::En);
    frame(&mut app, 180, 50);
    assert_eq!(app.loading.len(), 4);
    for n in 1..=4 {
        arrive(&mut app, n, 40, 40);
    }
    let fetched = app.spawned.borrow().len();
    app.card_view = Some(card_with("Another card."));
    frame(&mut app, 180, 50);
    app.card_view = Some(card_with(&body));
    frame(&mut app, 180, 50);
    app.open_reader();
    frame(&mut app, 120, 50);
    assert!(app.loading.is_empty());
    assert_eq!(app.spawned.borrow().len(), fetched);
}

// spec: tui-images/keeping/same-image-in-two-places
#[test]
fn the_same_file_in_two_places_is_fetched_once_and_drawn_in_both() {
    let body = format!("{}\n\nBetween.\n\n{}", image(1, "one"), image(1, "two"));
    let mut app = inbox(&body, ProtocolType::Kitty, Lang::En);
    let before = app.spawned.borrow().len();
    frame(&mut app, 180, 50);
    frame(&mut app, 180, 50);
    assert_eq!((app.loading.len(), app.spawned.borrow().len() - before), (1, 1));
    arrive(&mut app, 1, 200, 100);
    let buffer = frame(&mut app, 180, 50);
    assert_eq!(drawn(&buffer).len(), 2, "{}", text(&buffer));
}

// spec: tui-images/keeping/kept-small
#[test]
fn a_large_screenshot_is_kept_at_the_size_it_can_be_drawn() {
    let mut app = inbox(&image(1, "shot"), ProtocolType::Kitty, Lang::En);
    frame(&mut app, 180, 50);
    arrive(&mut app, 1, 1170, 2532);
    let (width, height) = app.pictures.kept_pixels(&route(1)).unwrap();
    assert!(width <= 185 && height <= 400, "{width}×{height}");
}

// spec: tui-images/keeping/at-most-32
#[test]
fn at_most_32_images_are_kept_and_the_one_drawn_longest_ago_gives_way() {
    let mut app = inbox("Nothing yet.", ProtocolType::Kitty, Lang::En);
    for n in 1..=32 {
        app.card_view = Some(card_with(&image(n, "shot")));
        frame(&mut app, 180, 50);
        arrive(&mut app, n, 20, 20);
        frame(&mut app, 180, 50);
    }
    app.card_view = Some(card_with(&image(33, "shot")));
    frame(&mut app, 180, 50);
    arrive(&mut app, 33, 20, 20);
    assert_eq!(app.pictures.kept(), 32);
    assert!(!app.pictures.has(&route(1)) && app.pictures.has(&route(2)) && app.pictures.has(&route(33)));
    app.card_view = Some(card_with(&image(1, "shot")));
    frame(&mut app, 180, 50);
    assert!(app.loading.contains(&route(1)), "showing it again fetches it again");
}


/// The cell that starts each image of the screen, with everything it sends to the terminal.
fn starts(buffer: &Buffer) -> Vec<String> {
    buffer.content.iter().map(|cell| cell.symbol()).filter(|symbol| symbol.contains("_G")).map(|symbol| symbol.split(PLACEHOLDER).next().unwrap().to_owned()).collect()
}

const DRAWN: &str = "two images ";

#[test]
#[ignore = "started by inside_tmux_each_image_goes_out_through_tmux"]
fn a_card_with_two_images_in_the_terminal_of_this_process() {
    use ratatui_image::picker::cap_parser::Response;
    let mut app = card_screen(card_with(&two_images(1)), Lang::En);
    app.pictures = pictures::Pictures::new(Some(terminal_query::picker_from(&[Response::Kitty, Response::CellSize(Some((10, 20)))])));
    frame(&mut app, 200, 60);
    arrive(&mut app, 10, 300, 200);
    arrive(&mut app, 11, 640, 200);
    let buffer = frame(&mut app, 200, 60);
    let places: Vec<[u16; 4]> = drawn(&buffer).iter().map(|place| [place.x, place.y, place.width, place.height]).collect();
    println!("\n{DRAWN}{}", json!({"places": places, "starts": starts(&buffer)}));
}

fn drawn_with(terminal: &[(&str, &str)]) -> serde_json::Value {
    let name = module_path!().split_once("::").unwrap().1;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--ignored", "--exact", "--nocapture", &format!("{name}::a_card_with_two_images_in_the_terminal_of_this_process")]);
    for variable in ["TERM", "TERM_PROGRAM", "TMUX", "ITERM_SESSION_ID", "WEZTERM_EXECUTABLE", "KONSOLE_VERSION"] {
        child.env_remove(variable);
    }
    let out = child.env("RUST_TEST_THREADS", "1").env("PATH", "/nowhere").envs(terminal.iter().copied()).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let line = said.lines().find_map(|line| line.strip_prefix(DRAWN)).unwrap_or_else(|| panic!("{said}\n{}", String::from_utf8_lossy(&out.stderr)));
    serde_json::from_str(line).unwrap()
}

/// What the terminal behind tmux receives of `sent`, and what tmux keeps for itself.
fn passed_through(sent: &str) -> (String, String) {
    let (mut passed, mut rest) = (String::new(), sent);
    while let Some(wrapped) = rest.strip_prefix("\u{1b}Ptmux;") {
        let mut chars = wrapped.char_indices();
        rest = loop {
            match chars.next().unwrap_or_else(|| panic!("the passthrough never ends: {sent:?}")) {
                (_, '\u{1b}') => match chars.next() {
                    Some((_, '\u{1b}')) => passed.push('\u{1b}'),
                    Some((at, '\\')) => break &wrapped[at + 1..],
                    other => panic!("an escape byte is not doubled before {other:?}"),
                },
                (_, c) => passed.push(c),
            }
        };
    }
    (passed, rest.to_owned())
}

/// Each run draws a number of its own for every image.
fn unnumbered(graphics: &str) -> String {
    let mut parts = graphics.split(",i=");
    let first = parts.next().unwrap().to_owned();
    parts.fold(first, |out, part| out + ",i=#" + part.trim_start_matches(|c: char| c.is_ascii_digit()))
}

// spec: tui-images/inline/inside-tmux
#[test]
fn inside_tmux_each_image_goes_out_through_tmux() {
    let texts = |drawn: &serde_json::Value| -> Vec<String> { serde_json::from_value(drawn["starts"].clone()).unwrap() };
    let plain = drawn_with(&[("TERM", "xterm-kitty")]);
    assert_eq!((texts(&plain).len(), plain["places"].as_array().unwrap().len()), (2, 2), "{plain}");
    for terminal in [[("TERM", "tmux-256color")], [("TERM_PROGRAM", "tmux")]] {
        let inside = drawn_with(&terminal);
        assert_eq!(inside["places"], plain["places"], "{terminal:?}");
        assert_eq!(texts(&inside).len(), 2, "{terminal:?}");
        for (inside, plain) in texts(&inside).iter().zip(texts(&plain)) {
            let (passed, kept) = passed_through(inside);
            assert!(passed.starts_with("\u{1b}_G") && !kept.contains("_G"), "{terminal:?} sends graphics outside the passthrough: {kept:?}");
            let graphics = &plain[..plain.rfind("\u{1b}\\").unwrap() + 2];
            assert!(unnumbered(&passed) == unnumbered(graphics), "{terminal:?} sends other graphics than without tmux");
        }
    }
}
