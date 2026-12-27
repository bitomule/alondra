// implements: tui-images
//! Every image the TUI shows: fetched once when a card on screen asks for it, shrunk away from the
//! drawing, kept up to a limit, sized in cells from the terminal's font and drawn whole in the rows
//! the text reserved for it.

use std::collections::HashMap;
use std::sync::Arc;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use super::files::{self, FileBody};
use super::md::{self, Block, Kind, Place, Shown, Tiles};

pub const KEPT: usize = 32;
const FONT: (u16, u16) = (10, 20);
const PROTOCOLS_PER_IMAGE: usize = 4;
const GRID_GAP: usize = md::GRID_GAP;
const LABEL_MAX: usize = 16;
const COLUMN_MIN: usize = 6;

/// Where the images are shown, which decides the key that opens one without graphics.
#[derive(Clone, Copy)]
pub enum Host {
    Detail,
    Reader { cursor: usize },
}

struct Kept {
    image: Arc<image::DynamicImage>,
    pixels: (u32, u32),
    shown: u64,
    drawn: HashMap<(u16, u16), StatefulProtocol>,
}

#[derive(Default)]
pub struct Pictures {
    /// The terminal's graphics protocol and font, found once when the TUI starts.
    pub picker: Option<Picker>,
    kept: HashMap<String, Kept>,
    failed: HashMap<String, String>,
    /// Images the card on screen has no room to keep: shown as the line that opens them.
    crowded: std::collections::HashSet<String>,
    wanted: Vec<String>,
    previews: HashMap<u64, StatefulProtocol>,
    stamp: u64,
    frame: u64,
    columns: u16,
}

impl Pictures {
    pub fn new(picker: Option<Picker>) -> Self {
        Pictures { picker, columns: 80, ..Default::default() }
    }

    pub fn graphics(&self) -> bool {
        self.picker.as_ref().is_some_and(|picker| files::graphics(picker.protocol_type()).is_some())
    }

    fn font(&self) -> (u16, u16) {
        self.picker.as_ref().map_or(FONT, |picker| {
            let font = picker.font_size();
            (font.width.max(1), font.height.max(1))
        })
    }

    pub fn begin_frame(&mut self, columns: u16) {
        self.columns = columns;
        self.frame = self.stamp + 1;
    }

    /// The routes the last frame showed and does not have yet.
    pub fn take_wanted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    pub fn has(&self, route: &str) -> bool {
        self.kept.contains_key(route) || self.failed.contains_key(route) || self.crowded.contains(route)
    }

    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.kept.len()
    }

    #[cfg(test)]
    pub fn kept_pixels(&self, route: &str) -> Option<(u32, u32)> {
        self.kept.get(route).map(|kept| (kept.image.width(), kept.image.height()))
    }

    /// Reads a downloaded file, shrinking an image to the largest size this terminal can draw.
    /// It runs on the thread that downloads, so decoding never holds a frame.
    pub fn loader(&self) -> impl Fn(Vec<u8>) -> FileBody + Send + 'static {
        let (width, height) = self.font();
        let bound = (u32::from(self.columns) * u32::from(width), md::IMAGE_MAX_ROWS as u32 * u32::from(height));
        move |bytes| match FileBody::classify(bytes) {
            FileBody::Image { image, pixels } if pixels.0 > bound.0 || pixels.1 > bound.1 => {
                FileBody::Image { image: Arc::new(image.thumbnail(bound.0, bound.1)), pixels }
            }
            body => body,
        }
    }

    pub fn arrived(&mut self, route: &str, image: Arc<image::DynamicImage>, pixels: (u32, u32)) {
        self.failed.remove(route);
        if !self.kept.contains_key(route) && self.kept.len() >= KEPT {
            let oldest = self.kept.iter().min_by_key(|(_, kept)| kept.shown).map(|(route, kept)| (route.clone(), kept.shown));
            match oldest {
                Some((oldest, shown)) if shown < self.frame => {
                    self.kept.remove(&oldest);
                }
                _ => {
                    self.crowded.insert(route.to_owned());
                    return;
                }
            }
        }
        self.stamp += 1;
        self.kept.insert(route.to_owned(), Kept { image, pixels, shown: self.stamp, drawn: HashMap::new() });
    }

    pub fn failed(&mut self, route: &str, error: &str) {
        self.failed.insert(route.to_owned(), error.to_owned());
    }

    /// Gives every image block and screenshot grid of a card on screen its size or the line that
    /// stands for it, and notes what still has to be fetched.
    pub fn arrange(&mut self, blocks: &mut [Block], width: usize, host: Host) {
        self.crowded.retain(|route| blocks.iter().any(|block| block.targets.iter().any(|t| &t.url == route)));
        let cursor = match host {
            Host::Reader { cursor } => Some(cursor),
            Host::Detail => None,
        };
        for (at, block) in blocks.iter_mut().enumerate() {
            let indent = 2 * block.depth;
            let inner = width.saturating_sub(indent).max(8);
            let route = block.targets.first().map(|t| t.url.clone()).unwrap_or_default();
            let name = block.targets.first().map(|t| md::one_line(&t.label)).unwrap_or_default();
            match &mut block.kind {
                Kind::Image { shown, attached: None } => {
                    *shown = match self.graphics() {
                        true => self.show(&route, &name, inner),
                        false => Shown::Note(line_that_opens(&name, host)),
                    };
                }
                Kind::Image { shown, attached: Some(size) } => {
                    let size = *size;
                    let graphics = self.graphics();
                    let sized = self.show(&route, &name, inner);
                    let caption = self.kept.get(&route).map(|kept| files::image_caption(kept.pixels, size));
                    *shown = match caption {
                        Some(caption) => {
                            block.lines = vec![md::text(&caption)];
                            if graphics { sized } else { Shown::Written }
                        }
                        None => sized,
                    };
                }
                Kind::Grid(grid) => {
                    grid.tiles = match self.graphics().then(|| columns_of(grid, inner)).flatten() {
                        Some((label, column)) => {
                            let cells = grid.rows.iter().map(|row| {
                                row.cells.iter().map(|cell| cell.and_then(|target| block.targets.get(target)).map(|target| {
                                    self.show(&target.url, &md::one_line(&target.label), usize::from(column))
                                })).collect()
                            }).collect();
                            Tiles::Drawn { label, column, cells }
                        }
                        None if !self.graphics() && cursor == Some(at) => Tiles::Listed,
                        None => Tiles::Written,
                    };
                }
                _ => {}
            }
        }
    }

    fn show(&mut self, route: &str, name: &str, width: usize) -> Shown {
        let font = self.font();
        if let Some(kept) = self.kept.get_mut(route) {
            self.stamp += 1;
            kept.shown = self.stamp;
            let (cols, rows) = cells((kept.image.width(), kept.image.height()), font, width);
            return Shown::Sized { cols, rows };
        }
        if let Some(error) = self.failed.get(route) {
            return Shown::Note(trf!("📷 {name} · Could not load it: {error}", "📷 {name} · No he podido cargarla: {error}"));
        }
        if self.crowded.contains(route) {
            return Shown::Note(format!("📷 {name}"));
        }
        if !self.wanted.iter().any(|wanted| wanted == route) {
            self.wanted.push(route.to_owned());
        }
        Shown::Note(trf!("📷 {name} · Loading…", "📷 {name} · Cargando…"))
    }

    /// Draws the images `places` reserved in a document `area` shows from row `scroll`. One the
    /// scroll cuts says where it is instead of being half drawn.
    pub fn draw(&mut self, f: &mut Frame, places: &[Place], scroll: usize, area: Rect) {
        let height = usize::from(area.height);
        let mut hinted = std::collections::BTreeSet::new();
        for place in places {
            let (top, end) = (place.line, place.line + usize::from(place.rows));
            if end <= scroll || top >= scroll + height {
                continue;
            }
            if top < scroll || end > scroll + height {
                let y = area.y + (top.max(scroll) - scroll) as u16;
                if hinted.insert(y) {
                    let line = Line::from(Span::styled(
                        tr!("↕ scroll to see the whole image", "↕ desplázate para ver la imagen entera"),
                        Style::new().fg(Color::DarkGray),
                    ));
                    let x = area.x + if hinted.len() > 1 { 0 } else { place.indent };
                    f.render_widget(Paragraph::new(line), Rect { x, y, width: area.right().saturating_sub(x), height: 1 });
                }
                continue;
            }
            let rect = Rect {
                x: area.x + place.x,
                y: area.y + (top - scroll) as u16,
                width: place.cols,
                height: place.rows,
            }
            .intersection(area);
            let (Some(picker), Some(kept)) = (&self.picker, self.kept.get_mut(&place.route)) else { continue };
            let size = (rect.width, rect.height);
            if kept.drawn.len() >= PROTOCOLS_PER_IMAGE && !kept.drawn.contains_key(&size) {
                kept.drawn.clear();
            }
            let state = kept.drawn.entry(size).or_insert_with(|| picker.new_resize_protocol((*kept.image).clone()));
            draw_protocol(f, rect, state);
        }
    }

    /// The preview of an image attached in the composer, by chip; only a terminal that draws it
    /// has one.
    pub fn add_preview(&mut self, chip: u64, image: image::DynamicImage) {
        if let Some(picker) = self.picker.as_ref().filter(|_| self.graphics()) {
            self.previews.insert(chip, picker.new_resize_protocol(image));
        }
    }

    pub fn has_preview(&self, chip: u64) -> bool {
        self.previews.contains_key(&chip)
    }

    pub fn forget_preview(&mut self, chip: u64) {
        self.previews.remove(&chip);
    }

    pub fn draw_preview(&mut self, f: &mut Frame, chip: u64, area: Rect) {
        if let Some(state) = self.previews.get_mut(&chip) {
            draw_protocol(f, area, state);
        }
    }
}

fn draw_protocol(f: &mut Frame, area: Rect, state: &mut StatefulProtocol) {
    f.render_stateful_widget(ratatui_image::StatefulImage::default(), area, state);
}

fn line_that_opens(name: &str, host: Host) -> String {
    match host {
        Host::Detail => trf!("📷 {name} · Image · o opens the card to see it", "📷 {name} · Imagen · o abre la tarjeta para verla"),
        Host::Reader { .. } => trf!("📷 {name} · Image · v opens it in Preview", "📷 {name} · Imagen · v la abre en Vista Previa"),
    }
}

/// The cells an image of `pixels` takes at `width`: its own size, smaller when it is wider than
/// that, and never taller than `md::IMAGE_MAX_ROWS`, keeping its proportions.
pub fn cells(pixels: (u32, u32), font: (u16, u16), width: usize) -> (u16, u16) {
    let (w, h) = (u64::from(pixels.0.max(1)), u64::from(pixels.1.max(1)));
    let (font_w, font_h) = (u64::from(font.0.max(1)), u64::from(font.1.max(1)));
    let natural = |size: u64, cell: u64| u16::try_from(size.div_ceil(cell)).unwrap_or(u16::MAX);
    let width = width.max(1) as u64;
    let rows = md::image_rows(natural(w, font_w), natural(h, font_h), width as usize) as u64;
    let shrunk = w * (rows * font_h).min(h) / h;
    let cols = shrunk.max(1).div_ceil(font_w).min(width);
    (cols as u16, rows as u16)
}

/// The width of a grid's label column and of each of its image columns, when it fits.
fn columns_of(grid: &md::Grid, width: usize) -> Option<(u16, u16)> {
    let columns = grid.header.len().checked_sub(1).filter(|columns| *columns > 0)?;
    let widest = grid.rows.iter().map(|row| md::str_width(&row.label)).chain(grid.header.first().map(|h| md::str_width(h))).max().unwrap_or(0);
    let label = widest.clamp(1, LABEL_MAX.min(width / 4).max(1));
    let column = width.checked_sub(label + GRID_GAP * columns)? / columns;
    (column >= COLUMN_MIN).then_some((label as u16, column as u16))
}
