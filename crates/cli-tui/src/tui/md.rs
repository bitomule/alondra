// implements: task-specs-screen
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub(crate) use alondra_core::markdown::html;
mod marks;
mod mermaid;

pub const QUOTE_MAX: usize = 200;
const CODE: Color = Color::Indexed(180);
use super::palette::{ACCENT, DIM, TEXT, title_text};
const CELL_WORD_MAX: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Heading(u8),
    Para,
    Item(String),
    Code(Option<String>),
    Quote,
    Row {
        header: bool,
        aligns: Vec<Alignment>,
    },
    Rule,
    Label,
    /// A stored image, drawn where it is written; `attached` marks a file attached to the card,
    /// with its size, drawn under a caption.
    Image {
        shown: Shown,
        attached: Option<Option<u64>>,
    },
    /// A table of stored images: captions over the columns, a label beside each row.
    Grid(Box<Grid>),
    /// The top edge of a sheet, its title in it and what it is on the right, or its bottom edge.
    Frame {
        right: Option<String>,
    },
    /// The line that heads a scenario or folds some: its mark, its title, and on the right what
    /// it is.
    Head {
        glyph: &'static str,
        right: Vec<(String, Color)>,
    },
    /// A step in its lane: the lane's name in a column of `width`, the text beside it.
    Lane {
        label: String,
        width: u16,
    },
    /// A line of a sheet in one color.
    Toned(Color),
    /// Mermaid text, drawn.
    Diagram,
    /// Mermaid text Alondra wrote, drawn with its texts folded when they are long, or these lines
    /// where the drawing still does not fit.
    Listed(Vec<String>),
    /// An option of a card: its key and what choosing it does, then what happens.
    Choice { key: String, color: Color },
}

/// How an image shows, as `pictures` decided for the pane it is in.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// As its words.
    Written,
    /// Drawn in `cols`×`rows` cells.
    Sized { cols: u16, rows: u16 },
    /// A line standing in its place.
    Note(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub header: Vec<String>,
    pub rows: Vec<GridRow>,
    /// The table's own rows, for a place that shows it as text.
    table: Vec<Block>,
    pub tiles: Tiles,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    pub label: String,
    /// The block's target each cell after the label draws, none for an empty cell.
    pub cells: Vec<Option<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tiles {
    Written,
    /// As text, with its images numbered under it.
    Listed,
    Drawn { label: u16, column: u16, cells: Vec<Vec<Option<Shown>>> },
}

pub const GRID_GAP: usize = 2;

/// An image reserved in rendered text: where its rows start and what it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub line: usize,
    pub indent: u16,
    pub x: u16,
    pub cols: u16,
    pub rows: u16,
    pub route: String,
}

pub fn text(text: &str) -> Text {
    vec![Run { text: text.to_string(), fmt: Fmt::default() }]
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Fmt {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
    host: bool,
    /// Stands in for an image (its glyph, or its file name when it has no alt text): shown, never quoted.
    mark: bool,
    /// The block's target this text opens.
    href: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetKind {
    Link,
    Image,
    /// A file Alondra stores, by its content route.
    Stored,
    /// A path on this Mac written in the text, opened only if it is a file or folder that exists.
    Path,
    /// Another screen of Alondra, by its view key.
    View,
}

/// Something a block lets the user open: a link, an image, or the file it stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub kind: TargetKind,
    pub url: String,
    pub label: String,
}

impl Target {
    /// Only the web and mail open from a document: anything else would run whatever an agent wrote.
    pub fn openable(&self) -> bool {
        self.stored().is_some() || (web(&self.url) && !self.url.chars().any(char::is_control))
    }

    pub fn local(&self) -> bool {
        self.kind != TargetKind::Path && self.stored().is_none() && !self.url.contains(':')
    }

    /// The daemon's route to the file this opens: an attachment, or an image the document's
    /// author had copied into Alondra's files folder.
    pub fn stored(&self) -> Option<&str> {
        match self.kind {
            TargetKind::Stored => Some(&self.url),
            TargetKind::Image => crate::doc_images::stored_image(&self.url).map(|_| self.url.as_str()),
            TargetKind::Link | TargetKind::Path | TargetKind::View => None,
        }
    }
}

/// The paths written in a text: absolute or under `~`, with at least two components, without the
/// punctuation or quotes around them.
pub fn paths_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for word in text.split_whitespace() {
        let path = word
            .trim_start_matches(['(', '[', '<', '"', '\'', '`'])
            .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '>', '"', '\'', '`']);
        let rooted = path.starts_with('/') || path.starts_with("~/");
        if rooted
            && !path.starts_with("//")
            && path.matches('/').count() >= 2
            && !path.chars().any(char::is_control)
            && !out.iter().any(|seen| seen == path)
        {
            out.push(path.to_owned());
        }
    }
    out
}

/// Lets the reader open and copy the paths a block mentions, next to its links.
pub fn add_path_targets(blocks: &mut [Block]) {
    for block in blocks {
        if matches!(
            block.kind,
            Kind::Rule | Kind::Label | Kind::Image { .. }
        ) {
            continue;
        }
        for path in paths_in(&block.plain()) {
            if !block.targets.iter().any(|target| target.url == path) {
                block.targets.push(Target { kind: TargetKind::Path, label: path.clone(), url: path });
            }
        }
    }
}

fn prefixed(prefix: &Span<'static>, spans: Vec<Span<'static>>) -> Line<'static> {
    Line::from(std::iter::once(prefix.clone()).chain(spans).collect::<Vec<_>>())
}

fn web(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "mailto"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    text: String,
    fmt: Fmt,
}

pub type Text = Vec<Run>;

/// `lines` holds a text split at its hard breaks, the lines of a code block, or the cells of a table row.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub depth: usize,
    pub lines: Vec<Text>,
    pub targets: Vec<Target>,
    /// What a comment on it quotes, when that is not its own text.
    pub says: Option<String>,
    /// It takes no comment: a heading inside a sheet.
    pub silent: bool,
    /// What the reader folds or unfolds from this block.
    pub fold: Option<String>,
}

impl Block {
    fn new(kind: Kind, depth: usize) -> Self {
        let lines = if matches!(kind, Kind::Row { .. } | Kind::Rule) {
            vec![]
        } else {
            vec![vec![]]
        };
        Block {
            kind,
            depth,
            lines,
            targets: vec![],
            says: None,
            silent: false,
            fold: None,
        }
    }

    fn plain_text(kind: Kind, text: &str) -> Self {
        Block {
            kind,
            depth: 0,
            lines: vec![vec![Run {
                text: text.to_string(),
                fmt: Fmt::default(),
            }]],
            targets: vec![],
            says: None,
            silent: false,
            fold: None,
        }
    }

    /// A block of a sheet, one line of text per line of `text`.
    pub fn of_sheet(kind: Kind, depth: usize, text: &str) -> Self {
        let lines = text.split('\n').map(|line| vec![Run { text: line.to_string(), fmt: Fmt::default() }]).collect();
        Block { kind, depth, lines, targets: vec![], says: None, silent: true, fold: None }
    }

    /// A comment on it quotes `quote`.
    pub fn saying(mut self, quote: &str) -> Self {
        self.says = Some(quote.to_string());
        self.silent = false;
        self
    }

    /// The cells of a table row.
    pub fn row(header: bool, cells: &[String], depth: usize) -> Self {
        let lines = cells.iter().map(|cell| vec![Run { text: cell.clone(), fmt: Fmt::default() }]).collect();
        Block { kind: Kind::Row { header, aligns: vec![Alignment::None; cells.len()] }, depth, lines, targets: vec![], says: None, silent: true, fold: None }
    }

    pub fn opening(mut self, target: Target) -> Self {
        self.targets.push(target);
        self
    }

    pub fn label(text: &str) -> Self {
        Block::plain_text(Kind::Label, text)
    }

    pub fn toned(text: &str, color: Color) -> Self {
        Block::of_sheet(Kind::Toned(color), 0, text)
    }

    pub fn choice(key: &str, color: Color, label: &str, description: Option<&str>) -> Self {
        let text = std::iter::once(label).chain(description).collect::<Vec<_>>().join("\n");
        Block::of_sheet(Kind::Choice { key: key.to_owned(), color }, 0, &text)
    }

    pub fn para(text: &str) -> Self {
        Block::plain_text(Kind::Para, text)
    }

    /// An image attached to a card, of `size` bytes.
    pub fn attached_image(name: &str, route: &str, size: Option<u64>) -> Self {
        let kind = Kind::Image { shown: Shown::Written, attached: Some(size) };
        Block::plain_text(kind, &format!("📷 {name}")).opening(Target {
            kind: TargetKind::Stored,
            url: route.to_string(),
            label: name.to_string(),
        })
    }

    /// The text as written, to copy: its lines keep their breaks, with no gutter, wrap or border.
    pub fn source(&self) -> String {
        let (sep, lines): (&str, Vec<String>) = match self.kind {
            Kind::Row { .. } => (" | ", self.lines.iter().map(|c| plain(c).trim().to_owned()).collect()),
            _ => ("\n", self.lines.iter().map(|l| plain(l)).collect()),
        };
        lines.join(sep).trim().to_string()
    }

    pub fn plain(&self) -> String {
        let (sep, lines): (&str, Vec<String>) = match self.kind {
            Kind::Row { .. } => (
                " | ",
                self.lines.iter().map(|c| one_line(&plain(c))).collect(),
            ),
            Kind::Code(_) => (
                " ",
                self.lines.iter().map(|l| one_line(&plain(l))).collect(),
            ),
            _ => (
                "\n",
                self.lines.iter().map(|l| one_line(&plain(l))).collect(),
            ),
        };
        lines.join(sep).trim().to_string()
    }

    pub fn quote(&self) -> String {
        match &self.says {
            Some(says) => clip(&one_line(says), QUOTE_MAX),
            None => clip(&one_line(&self.plain()), QUOTE_MAX),
        }
    }

    pub fn commentable(&self) -> bool {
        !self.silent && !matches!(self.kind, Kind::Rule | Kind::Label)
    }

    /// Where the reader's cursor stops: what takes a comment, folds or opens something.
    pub fn selectable(&self) -> bool {
        self.commentable() || self.fold.is_some() || !self.targets.is_empty()
    }
}

fn plain(text: &[Run]) -> String {
    text.iter()
        .filter(|r| !r.fmt.host && !r.fmt.mark)
        .map(|r| r.text.as_str())
        .collect()
}

pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    }
}

fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

#[derive(Default)]
struct Builder {
    out: Vec<Block>,
    cur: Option<Block>,
    item_text: bool,
    lists: Vec<Option<u64>>,
    quotes: usize,
    aligns: Vec<Alignment>,
    emphasis: usize,
    strong: usize,
    strike: usize,
    links: Vec<Open>,
    code: Option<String>,
    /// An HTML tag or comment the last HTML line left open.
    html_rest: String,
}

/// A link or image being read: the destination whose host it shows, where its text starts on the
/// line, and the block target it opens.
struct Open {
    host_of: String,
    at: usize,
    target: Option<u8>,
    image: bool,
    html: bool,
}

impl Builder {
    fn nesting(&self) -> usize {
        self.lists.len() + self.quotes
    }

    fn flush(&mut self) {
        if let Some(b) = self.cur.take() {
            self.out.push(b);
        }
        self.item_text = false;
    }

    fn open(&mut self, kind: Kind, depth: usize) {
        self.flush();
        self.cur = Some(Block::new(kind, depth));
    }

    fn open_text(&mut self) {
        if self.item_text {
            self.item_text = false;
            return;
        }
        match self.quotes {
            0 => self.open(Kind::Para, self.nesting()),
            _ => self.open(Kind::Quote, self.nesting() - 1),
        }
    }

    fn current_line(&self) -> String {
        self.cur
            .as_ref()
            .and_then(|b| b.lines.last())
            .map(|l| plain(l))
            .unwrap_or_default()
    }

    fn push(&mut self, text: &str, host: bool) {
        self.push_fmt(
            text,
            Fmt {
                host,
                ..Fmt::default()
            },
        );
    }

    fn push_fmt(&mut self, text: &str, extra: Fmt) {
        if self.cur.is_none() {
            self.open_text();
        }
        let href = self
            .links
            .iter()
            .rev()
            .find(|o| !o.image && o.target.is_some())
            .or_else(|| self.links.iter().rev().find(|o| o.target.is_some()))
            .and_then(|o| o.target);
        let fmt = Fmt {
            bold: self.strong > 0,
            italic: self.emphasis > 0,
            strike: self.strike > 0,
            link: href.is_some() && !extra.host,
            href: href.filter(|_| !extra.host),
            ..extra
        };
        let Some(b) = self.cur.as_mut() else { return };
        if b.lines.is_empty() {
            b.lines.push(vec![]);
        }
        let line = b.lines.last_mut().expect("a line was just ensured");
        match line.last_mut() {
            Some(r) if r.fmt == fmt => r.text.push_str(text),
            _ => line.push(Run {
                text: text.to_string(),
                fmt,
            }),
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => match self.code.as_mut() {
                Some(code) => code.push_str(&t),
                None => self.push(&t, false),
            },
            Event::Code(t) => self.push_fmt(
                &t,
                Fmt {
                    code: true,
                    ..Fmt::default()
                },
            ),
            Event::InlineHtml(t) | Event::Html(t) => self.html(&t),
            Event::InlineMath(t) | Event::DisplayMath(t) | Event::FootnoteReference(t) => {
                self.push(&t, false)
            }
            Event::SoftBreak => self.push(" ", false),
            Event::HardBreak => self.hard_break(),
            Event::Rule => {
                self.open(Kind::Rule, self.nesting());
                self.flush();
            }
            Event::TaskListMarker(done) => {
                if let Some(Block {
                    kind: Kind::Item(marker),
                    ..
                }) = self.cur.as_mut()
                {
                    *marker = if done { "☑" } else { "☐" }.into();
                }
            }
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.open_text(),
            Tag::Heading { level, .. } => self.open(Kind::Heading(level as u8), self.nesting()),
            Tag::BlockQuote(_) => {
                self.flush();
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().map(str::to_string)
                    }
                    CodeBlockKind::Indented => None,
                };
                self.open(Kind::Code(lang), self.nesting());
                self.code = Some(String::new());
            }
            Tag::HtmlBlock => self.open(Kind::Para, self.nesting()),
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".into(),
                };
                self.open(Kind::Item(marker), self.nesting().saturating_sub(1));
                self.item_text = true;
            }
            Tag::Table(aligns) => {
                self.flush();
                self.aligns = aligns;
            }
            Tag::TableHead | Tag::TableRow => self.open(
                Kind::Row {
                    header: tag == Tag::TableHead,
                    aligns: self.aligns.clone(),
                },
                self.nesting(),
            ),
            Tag::TableCell => {
                if let Some(b) = self.cur.as_mut() {
                    b.lines.push(vec![]);
                }
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let url = match link_type {
                    LinkType::Email if !dest_url.starts_with("mailto:") => {
                        format!("mailto:{dest_url}")
                    }
                    _ => dest_url.to_string(),
                };
                let shown = matches!(link_type, LinkType::Autolink | LinkType::Email);
                self.open_link(TargetKind::Link, url, !shown, false);
            }
            Tag::Image { dest_url, .. } => {
                self.open_link(TargetKind::Image, dest_url.to_string(), true, false)
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::HtmlBlock => {
                let rest = std::mem::take(&mut self.html_rest);
                if !rest.is_empty() {
                    self.push(&rest, false);
                }
                self.close_html_block();
            }
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::Item
            | TagEnd::TableHead
            | TagEnd::TableRow => self.flush(),
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                let code = code.strip_suffix('\n').unwrap_or(&code);
                if let Some(b) = self.cur.as_mut() {
                    let fmt = Fmt {
                        code: true,
                        ..Fmt::default()
                    };
                    b.lines = code
                        .split('\n')
                        .map(|l| {
                            vec![Run {
                                text: l.replace('\t', "    "),
                                fmt,
                            }]
                        })
                        .collect();
                }
                self.flush();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => self.close_link(),
            _ => {}
        }
    }

    fn hard_break(&mut self) {
        match self.cur.as_mut() {
            Some(b) if !matches!(b.kind, Kind::Row { .. }) => b.lines.push(vec![]),
            _ => self.push(" ", false),
        }
    }

    fn target(&mut self, kind: TargetKind, url: String) -> Option<u8> {
        if self.cur.is_none() {
            self.open_text();
        }
        let targets = &mut self.cur.as_mut()?.targets;
        let at = match targets.iter().position(|t| t.kind == kind && t.url == url) {
            Some(at) => at,
            None => {
                targets.push(Target {
                    kind,
                    url,
                    label: String::new(),
                });
                targets.len() - 1
            }
        };
        u8::try_from(at).ok()
    }

    fn open_link(&mut self, kind: TargetKind, url: String, shows_host: bool, html: bool) {
        let host_of = if shows_host { url.clone() } else { String::new() };
        let target = self.target(kind, url);
        let image = kind == TargetKind::Image;
        self.links.push(Open {
            host_of,
            at: 0,
            target,
            image,
            html,
        });
        if image {
            self.push_fmt(
                "📷 ",
                Fmt {
                    mark: true,
                    ..Fmt::default()
                },
            );
        }
        let at = self.current_line().len();
        if let Some(open) = self.links.last_mut() {
            open.at = at;
        }
    }

    fn close_link(&mut self) {
        let Some(open) = self.links.last() else {
            return;
        };
        let line = self.current_line();
        let mut text = line.get(open.at..).unwrap_or_default().trim().to_string();
        let (image, target, dest) = (open.image, open.target, open.host_of.clone());
        let url = target
            .and_then(|t| self.cur.as_ref()?.targets.get(t as usize))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        if image && text.is_empty() {
            text = match crate::doc_images::stored_image(&url) {
                Some(_) => tr!("image", "imagen").to_string(),
                None => file_name(&url).to_string(),
            };
            self.push_fmt(
                &text,
                Fmt {
                    mark: true,
                    ..Fmt::default()
                },
            );
        }
        self.links.pop();
        if let Some(t) = target.and_then(|t| self.cur.as_mut()?.targets.get_mut(t as usize)) {
            if t.label.is_empty() {
                t.label = if text.is_empty() { url.clone() } else { text.clone() };
            }
        }
        let local = !url.is_empty() && !url.contains(':') && crate::doc_images::stored_image(&url).is_none();
        if image && self.links.iter().any(|o| !o.image && o.target.is_some()) {
            return;
        }
        if image && local {
            self.push(
                tr!(" (local image, not available here)", " (imagen local, no disponible aquí)"),
                true,
            );
        } else if let Some(h) = host(&dest).filter(|h| text != dest && text != *h) {
            self.push(&format!(" ({h})"), true);
        }
    }

    fn html(&mut self, t: &str) {
        let mut src = std::mem::take(&mut self.html_rest);
        src.push_str(t);
        let (pieces, rest) = html::pieces(&src);
        for piece in pieces {
            match piece {
                html::Piece::Text(text) => {
                    let text = collapse(&text);
                    let text = if self.line_ends_in_space() { text.trim_start() } else { &text };
                    if !text.is_empty() {
                        self.push(text, false);
                    }
                }
                html::Piece::Comment => {}
                html::Piece::Tag(tag) => self.html_tag(&tag),
            }
        }
        self.html_rest = rest.to_string();
    }

    fn html_tag(&mut self, tag: &html::Tag) {
        let closing = tag.closing;
        match tag.name.as_str() {
            "img" if !closing => {
                if let Some(src) = tag.attr("src").filter(|s| !s.is_empty()) {
                    self.open_link(TargetKind::Image, src.to_string(), true, true);
                    if let Some(alt) = tag.attr("alt") {
                        self.push(alt, false);
                    }
                    self.close_link();
                }
            }
            "img" | "source" => {}
            "a" if closing => {
                if self.links.last().is_some_and(|o| o.html) {
                    self.close_link();
                }
            }
            "a" => match tag.attr("href").filter(|h| !h.is_empty()) {
                Some(href) => self.open_link(TargetKind::Link, href.to_string(), true, true),
                None => self.links.push(Open {
                    host_of: String::new(),
                    at: 0,
                    target: None,
                    image: false,
                    html: true,
                }),
            },
            "b" | "strong" => {
                self.strong = if closing { self.strong.saturating_sub(1) } else { self.strong + 1 }
            }
            "i" | "em" => {
                self.emphasis = if closing {
                    self.emphasis.saturating_sub(1)
                } else {
                    self.emphasis + 1
                }
            }
            "br" => self.hard_break(),
            "p" | "div" | "center" | "details" | "summary" | "h1" | "h2" | "h3" | "h4" | "h5"
            | "h6" => {
                if !self.line_blank() {
                    self.hard_break();
                }
            }
            "span" | "picture" | "sub" | "sup" => {}
            _ => self.push(tag.raw, false),
        }
    }

    fn line_ends_in_space(&self) -> bool {
        self.cur
            .as_ref()
            .and_then(|b| b.lines.last())
            .is_none_or(|l| {
                l.iter()
                    .rev()
                    .find(|r| !r.text.is_empty())
                    .is_none_or(|r| r.text.ends_with(char::is_whitespace))
            })
    }

    fn line_blank(&self) -> bool {
        self.cur
            .as_ref()
            .and_then(|b| b.lines.last())
            .is_none_or(|l| blank(l))
    }

    /// An HTML block that only held layout (`<p align=center>`, `<br>`) leaves nothing behind.
    fn close_html_block(&mut self) {
        if let Some(b) = self.cur.as_mut() {
            while b.lines.len() > 1 && b.lines.last().is_some_and(|l| blank(l)) {
                b.lines.pop();
            }
            if b.targets.is_empty() && b.lines.iter().all(|l| blank(l)) {
                self.cur = None;
            }
        }
        self.flush();
    }
}

/// HTML text the way a browser lays it out: every run of spaces and line breaks is one space.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn blank(line: &[Run]) -> bool {
    line.iter().all(|r| r.text.trim().is_empty())
}

fn file_name(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(path)
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut b = Builder::default();
    for event in Parser::new_ext(
        text,
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
    ) {
        b.event(event);
    }
    b.flush();
    pictured(grids(b.out))
}

/// The target a stretch of runs belongs to when it is a stored image.
fn stored_at(block: &Block, run: &Run) -> Option<u8> {
    let href = run.fmt.href?;
    let target = block.targets.get(usize::from(href))?;
    (target.kind == TargetKind::Image && target.stored().is_some()).then_some(href)
}

fn image_block(source: &Block, href: u8, runs: &[Run], depth: usize) -> Block {
    let mut target = source.targets[usize::from(href)].clone();
    let alt = one_line(&runs.iter().filter(|r| !r.fmt.mark).map(|r| r.text.as_str()).collect::<String>());
    if !alt.is_empty() {
        target.label = alt;
    }
    let mut block = Block::new(Kind::Image { shown: Shown::Written, attached: None }, depth);
    block.lines = vec![runs.to_vec()];
    block.targets = vec![target];
    block
}

/// The text of a block around its images, keeping only the targets it still opens.
fn text_block(source: &Block, lines: Vec<Text>) -> Block {
    let mut block = Block { lines, targets: vec![], ..source.clone() };
    let mut kept: Vec<u8> = vec![];
    for run in block.lines.iter_mut().flatten() {
        let Some(href) = run.fmt.href else { continue };
        let at = kept.iter().position(|k| *k == href).unwrap_or_else(|| {
            kept.push(href);
            block.targets.push(source.targets[usize::from(href)].clone());
            kept.len() - 1
        });
        run.fmt.href = u8::try_from(at).ok();
    }
    block
}

/// Each stored image of a paragraph, item or quote becomes a block of its own where it is written.
fn pictured(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = vec![];
    for block in blocks {
        let splits = matches!(block.kind, Kind::Para | Kind::Item(_) | Kind::Quote)
            && block.lines.iter().flatten().any(|run| stored_at(&block, run).is_some());
        if !splits {
            out.push(block);
            continue;
        }
        let is_item = matches!(block.kind, Kind::Item(_));
        let depth = block.depth + usize::from(is_item);
        let mut written: Vec<Text> = vec![];
        let mut marker_shown = false;
        let mut rest = block.clone();
        if is_item {
            rest.depth = block.depth;
        }
        let flush = |written: &mut Vec<Text>, marker_shown: &mut bool, out: &mut Vec<Block>, force: bool| {
            let lines = std::mem::take(written);
            let blank_text = lines.iter().all(|line| blank(line));
            if blank_text && !(force && !*marker_shown) {
                return;
            }
            let mut text = text_block(&block, lines);
            if *marker_shown && matches!(text.kind, Kind::Item(_)) {
                text.kind = Kind::Para;
                text.depth = depth;
            }
            *marker_shown = true;
            out.push(text);
        };
        for line in &block.lines {
            written.push(vec![]);
            let mut at = 0;
            while at < line.len() {
                let image = stored_at(&block, &line[at]);
                let end = at + line[at..].iter().take_while(|run| stored_at(&block, run) == image).count();
                match image {
                    Some(href) => {
                        flush(&mut written, &mut marker_shown, &mut out, is_item);
                        marker_shown = true;
                        out.push(image_block(&block, href, &line[at..end], depth));
                        written.push(vec![]);
                    }
                    None => {
                        if let Some(current) = written.last_mut() {
                            current.extend_from_slice(&line[at..end]);
                        }
                    }
                }
                at = end;
            }
        }
        flush(&mut written, &mut marker_shown, &mut out, false);
    }
    out
}

/// The one stored image a table cell holds, `Ok(None)` for an empty one, `Err` for anything else.
fn cell_image(row: &Block, cell: &[Run]) -> Result<Option<Target>, ()> {
    let runs: Vec<&Run> = cell.iter().filter(|run| !run.text.trim().is_empty()).collect();
    let Some(first) = runs.first() else { return Ok(None) };
    let href = stored_at(row, first).ok_or(())?;
    if runs.iter().any(|run| run.fmt.href != Some(href)) || runs.iter().filter(|run| run.fmt.mark && run.text.starts_with('📷')).count() != 1 {
        return Err(());
    }
    let mut target = row.targets[usize::from(href)].clone();
    let alt = one_line(&runs.iter().filter(|r| !r.fmt.mark).map(|r| r.text.as_str()).collect::<String>());
    if !alt.is_empty() {
        target.label = alt;
    }
    Ok(Some(target))
}

fn grid(rows: &[Block]) -> Option<Block> {
    let (head, body) = rows.split_first()?;
    let columns = head.lines.len();
    if columns < 2 || body.is_empty() {
        return None;
    }
    let words = |cell: &Text| one_line(&plain(cell));
    let mut targets: Vec<Target> = vec![];
    let mut grid_rows = vec![];
    let mut lines = vec![text(&head.lines.iter().map(words).collect::<Vec<_>>().join(" | "))];
    for row in body {
        let label = row.lines.first().map(words).unwrap_or_default();
        let mut cells = vec![];
        let mut said = vec![label.clone()];
        for column in 1..columns {
            let image = row.lines.get(column).map_or(Ok(None), |cell| cell_image(row, cell)).ok()?;
            said.push(image.as_ref().map(|t| t.label.clone()).unwrap_or_default());
            cells.push(image.map(|target| {
                targets.push(target);
                targets.len() - 1
            }));
        }
        lines.push(text(&said.join(" | ")));
        grid_rows.push(GridRow { label, cells });
    }
    if targets.is_empty() {
        return None;
    }
    let grid = Grid { header: head.lines.iter().map(words).collect(), rows: grid_rows, table: rows.to_vec(), tiles: Tiles::Written };
    let mut block = Block::new(Kind::Grid(Box::new(grid)), head.depth);
    block.lines = lines;
    block.targets = targets;
    Some(block)
}

/// Turns each table of nothing but stored images after its first column into a grid.
fn grids(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = vec![];
    let mut table: Vec<Block> = vec![];
    let close = |table: &mut Vec<Block>, out: &mut Vec<Block>| match grid(table) {
        Some(grid) => {
            table.clear();
            out.push(grid);
        }
        None => out.append(table),
    };
    for block in blocks {
        match block.kind {
            Kind::Row { header, .. } => {
                if header {
                    close(&mut table, &mut out);
                }
                table.push(block);
            }
            _ => {
                close(&mut table, &mut out);
                out.push(block);
            }
        }
    }
    close(&mut table, &mut out);
    out
}

fn style(fmt: Fmt, base: Style) -> Style {
    let mut s = base;
    for (on, m) in [
        (fmt.bold, Modifier::BOLD),
        (fmt.italic, Modifier::ITALIC),
        (fmt.strike, Modifier::CROSSED_OUT),
    ] {
        if on {
            s = s.add_modifier(m);
        }
    }
    if fmt.code {
        s = s.fg(CODE);
    }
    if fmt.link {
        s = s.fg(Color::Cyan).add_modifier(Modifier::UNDERLINED);
    }
    if let Some(t) = fmt.href {
        s = s.underline_color(Color::Rgb(0, 0, t));
    }
    if fmt.host {
        s = s.fg(DIM);
    }
    s
}

fn spans(text: &[Run], base: Style, hosts: bool) -> Vec<Span<'static>> {
    text.iter()
        .filter(|r| hosts || !r.fmt.host)
        .map(|r| Span::styled(r.text.clone(), style(r.fmt, base)))
        .collect()
}

/// Markdown for a field that stays on one line: bold, italic, code and links keep their style, and
/// headings, paragraphs and list items join with « · », without their marks.
pub fn inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    for block in parse(text).iter().filter(|block| block.kind != Kind::Rule) {
        let mut joined: Vec<Span<'static>> = Vec::new();
        for line in &block.lines {
            let line = spans(line, base, false);
            if line.iter().all(|span| span.content.trim().is_empty()) {
                continue;
            }
            if !joined.is_empty() {
                joined.push(Span::styled(" ", base));
            }
            joined.extend(line);
        }
        if joined.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Span::styled(" · ", base));
        }
        out.extend(joined);
    }
    out
}

/// The words of `inline`, for a place that draws no styles: a key bar, a menu title.
pub fn inline_text(text: &str) -> String {
    inline(text, Style::new()).iter().map(|span| span.content.as_ref()).collect()
}

pub fn char_width(c: char) -> usize {
    let mut b = [0u8; 4];
    Span::raw(&*c.encode_utf8(&mut b)).width()
}

pub fn str_width(s: &str) -> usize {
    Span::raw(s).width()
}

pub fn truncate(s: &str, max: usize) -> String {
    if str_width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = char_width(c);
        if w + cw + 1 > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn prefix_width(p: &[Span]) -> usize {
    p.iter().map(Span::width).sum()
}

fn close_line(mut line: Vec<Span<'static>>) -> Line<'static> {
    while line
        .last()
        .is_some_and(|s| !s.content.is_empty() && s.content.trim().is_empty())
    {
        line.pop();
    }
    Line::from(line)
}

/// How a line that wraps on to the next one gives its text back when copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// The break stood where a space was.
    Space,
    /// The break cut a long word after a separator, with nothing between the two halves.
    Seamless,
}

/// An empty span at the end of a wrapped line: it draws nothing and says how to join the next line.
fn join_mark(join: Join) -> Span<'static> {
    let tag = match join {
        Join::Space => 0,
        Join::Seamless => 1,
    };
    Span::styled("", Style::new().underline_color(Color::Rgb(255, 255, tag)))
}

/// How the line joins the next one, when its text goes on there; `None` for a hard line end.
pub fn join_of(line: &Line) -> Option<Join> {
    let last = line.spans.last().filter(|s| s.content.is_empty())?;
    match last.style.underline_color {
        Some(Color::Rgb(255, 255, 0)) => Some(Join::Space),
        Some(Color::Rgb(255, 255, 1)) => Some(Join::Seamless),
        _ => None,
    }
}

fn broken(line: Vec<Span<'static>>, join: Join) -> Line<'static> {
    let mut line = close_line(line);
    line.spans.push(join_mark(join));
    line
}

enum Piece {
    Space(String, Style),
    Word(Vec<(char, Style)>),
}

fn pieces(spans: Vec<Span<'static>>) -> Vec<Piece> {
    let mut out: Vec<Piece> = vec![];
    for s in spans {
        for ch in s.content.chars() {
            if ch.is_whitespace() {
                match out.last_mut() {
                    Some(Piece::Space(text, style)) if *style == s.style => text.push(' '),
                    _ => out.push(Piece::Space(" ".into(), s.style)),
                }
            } else {
                match out.last_mut() {
                    Some(Piece::Word(chars)) => chars.push((ch, s.style)),
                    _ => out.push(Piece::Word(vec![(ch, s.style)])),
                }
            }
        }
    }
    out
}

fn chars_width(chars: &[(char, Style)]) -> usize {
    chars.iter().map(|(ch, _)| char_width(*ch)).sum()
}

fn push_chars(line: &mut Vec<Span<'static>>, chars: &[(char, Style)]) {
    let mut run = String::new();
    let mut style = None;
    for &(ch, st) in chars {
        if style.is_some_and(|s| s != st) {
            line.push(Span::styled(std::mem::take(&mut run), style.take().unwrap_or(st)));
        }
        style = Some(st);
        run.push(ch);
    }
    if let Some(style) = style {
        line.push(Span::styled(run, style));
    }
}

/// A word wider than a whole line breaks after a separator of a path, link or id (`/`, `-`, `_`,
/// `.`, `?`, `&`, `=`), never inside a run of letters unless one run alone is wider than the line.
fn word_segments(chars: &[(char, Style)]) -> Vec<&[(char, Style)]> {
    let mut out = vec![];
    let mut start = 0;
    for (i, (ch, _)) in chars.iter().enumerate() {
        if matches!(ch, '/' | '-' | '_' | '.' | '?' | '&' | '=') {
            out.push(&chars[start..=i]);
            start = i + 1;
        }
    }
    if start < chars.len() {
        out.push(&chars[start..]);
    }
    out
}

pub fn wrap(
    spans: Vec<Span<'static>>,
    width: usize,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    let width = width.max(4);
    let mut lines = vec![];
    let mut line = first.clone();
    let mut w = prefix_width(&first);
    let mut empty = true;
    let next_line = |line: &mut Vec<Span<'static>>, w: &mut usize, lines: &mut Vec<Line<'static>>, join: Join| {
        lines.push(broken(std::mem::replace(line, rest.clone()), join));
        *w = prefix_width(&rest);
    };
    for piece in pieces(spans) {
        match piece {
            Piece::Space(text, style) => {
                if empty {
                    continue;
                }
                let tw = str_width(&text);
                if w + tw < width {
                    line.push(Span::styled(text, style));
                    w += tw;
                } else {
                    next_line(&mut line, &mut w, &mut lines, Join::Space);
                    empty = true;
                }
            }
            Piece::Word(chars) => {
                let tw = chars_width(&chars);
                if w + tw > width && !empty {
                    next_line(&mut line, &mut w, &mut lines, Join::Space);
                    empty = true;
                }
                if w + tw <= width {
                    push_chars(&mut line, &chars);
                    w += tw;
                    empty = false;
                    continue;
                }
                for segment in word_segments(&chars) {
                    let sw = chars_width(segment);
                    if w + sw > width && !empty {
                        next_line(&mut line, &mut w, &mut lines, Join::Seamless);
                        empty = true;
                    }
                    if w + sw <= width {
                        push_chars(&mut line, segment);
                        w += sw;
                        empty = false;
                        continue;
                    }
                    let mut chunk: Vec<(char, Style)> = vec![];
                    for &(ch, style) in segment {
                        let cw = char_width(ch);
                        if w + cw > width && !chunk.is_empty() {
                            push_chars(&mut line, &std::mem::take(&mut chunk));
                            next_line(&mut line, &mut w, &mut lines, Join::Seamless);
                            empty = true;
                        }
                        chunk.push((ch, style));
                        w += cw;
                    }
                    push_chars(&mut line, &chunk);
                    empty = false;
                }
            }
        }
    }
    lines.push(close_line(line));
    lines
}

pub fn hard_wrap(text: &str, width: usize, prefix: Span<'static>, style: Style) -> Vec<Line<'static>> {
    let avail = width.saturating_sub(prefix.width()).max(1);
    let mut out = vec![];
    let mut cur = String::new();
    let mut w = 0;
    for ch in text.chars() {
        let cw = char_width(ch);
        if w + cw > avail {
            out.push(Line::from(vec![
                prefix.clone(),
                Span::styled(std::mem::take(&mut cur), style),
                join_mark(Join::Seamless),
            ]));
            w = 0;
        }
        cur.push(ch);
        w += cw;
    }
    out.push(Line::from(vec![prefix, Span::styled(cur, style)]));
    out
}

pub const IMAGE_MAX_ROWS: usize = 20;

/// The rows an image takes at `width` cells: its own size, smaller when it is wider than the
/// text, and never taller than `IMAGE_MAX_ROWS`.
pub fn image_rows(cols: u16, rows: u16, width: usize) -> usize {
    let (cols, rows) = (usize::from(cols.max(1)), usize::from(rows));
    let rows = if cols > width { (rows * width).div_ceil(cols) } else { rows };
    rows.clamp(1, IMAGE_MAX_ROWS)
}

pub struct Rendered {
    pub lines: Vec<Line<'static>>,
    pub ranges: Vec<(usize, usize)>,
}

fn joins_previous(prev: &Kind, cur: &Kind) -> bool {
    let sheet = |kind: &Kind| matches!(kind, Kind::Frame { .. } | Kind::Head { .. } | Kind::Lane { .. } | Kind::Toned(_) | Kind::Diagram | Kind::Listed(_));
    let inside = |kind: &Kind| sheet(kind) || matches!(kind, Kind::Row { .. } | Kind::Code(_) | Kind::Para | Kind::Quote);
    if (sheet(prev) && inside(cur)) || (sheet(cur) && inside(prev)) {
        return true;
    }
    if matches!(prev, Kind::Image { shown: Shown::Sized { .. }, .. }) {
        return true;
    }
    matches!(
        (prev, cur),
        (Kind::Item(_), Kind::Item(_)) | (Kind::Row { .. }, Kind::Row { .. })
    )
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Mode {
    #[default]
    Grid,
    Wrapped,
    Records,
}

#[derive(Default)]
struct Table {
    widths: Vec<usize>,
    header: Option<Vec<String>>,
    mode: Mode,
    ruled: bool,
}

fn table_at(blocks: &[Block], start: usize, width: usize) -> Table {
    let rows: Vec<&Block> = blocks[start..]
        .iter()
        .take_while(|b| matches!(b.kind, Kind::Row { .. }))
        .collect();
    let columns = rows.iter().map(|r| r.lines.len()).max().unwrap_or(0);
    let (mut natural, mut min) = (vec![0; columns], vec![0; columns]);
    for r in &rows {
        for (i, c) in r.lines.iter().enumerate() {
            // As drawn: the glyph of an image takes its column's width too.
            let text: String = c.iter().filter(|run| !run.fmt.host).map(|run| run.text.as_str()).collect();
            let w = str_width(&text);
            let word = text
                .split_whitespace()
                .map(str_width)
                .max()
                .unwrap_or(0)
                .min(CELL_WORD_MAX)
                .max(w.min(4));
            natural[i] = natural[i].max(w);
            min[i] = min[i].max(word);
        }
    }
    let gaps = 3 * columns.saturating_sub(1);
    let fits = |w: &[usize]| w.iter().sum::<usize>() + gaps <= width;
    let header = match rows.first() {
        Some(Block {
            kind: Kind::Row { header: true, .. },
            lines,
            ..
        }) => Some(lines.iter().map(|c| one_line(&plain(c))).collect()),
        _ => None,
    };
    let (mode, widths) = if fits(&natural) {
        (Mode::Grid, natural)
    } else if fits(&min) {
        (Mode::Wrapped, share(&natural, min, width - gaps))
    } else {
        (Mode::Records, natural)
    };
    let ruled = mode == Mode::Wrapped
        && rows.iter().any(|r| {
            matches!(r.kind, Kind::Row { header: false, .. })
                && row_cells(r, &widths, Style::new())
                    .iter()
                    .any(|c| c.len() > 1)
        });
    Table {
        widths,
        header,
        mode,
        ruled,
    }
}

/// Spare width goes to each column in proportion to its natural width, never past it.
fn share(natural: &[usize], mut widths: Vec<usize>, avail: usize) -> Vec<usize> {
    let mut spare = avail.saturating_sub(widths.iter().sum());
    while spare > 0 {
        let open: Vec<usize> = (0..widths.len())
            .filter(|&i| widths[i] < natural[i])
            .collect();
        let total: usize = open.iter().map(|&i| natural[i]).sum();
        if open.is_empty() || total == 0 {
            break;
        }
        let mut given = 0;
        for &i in &open {
            let add = (spare * natural[i] / total).min(natural[i] - widths[i]);
            widths[i] += add;
            given += add;
        }
        if given == 0 {
            for &i in open.iter().take(spare) {
                widths[i] += 1;
                given += 1;
            }
        }
        spare -= given;
    }
    widths
}

fn row_cells(b: &Block, widths: &[usize], base: Style) -> Vec<Vec<Line<'static>>> {
    b.lines
        .iter()
        .zip(widths)
        .map(|(c, &w)| {
            if w == 0 {
                vec![Line::default()]
            } else {
                wrap(spans(c, base, false), w, vec![], vec![])
            }
        })
        .collect()
}

fn pad(line: Line<'static>, width: usize, align: Alignment) -> Vec<Span<'static>> {
    let gap = width.saturating_sub(line.width());
    let (before, after) = match align {
        Alignment::Right => (gap, 0),
        Alignment::Center => (gap / 2, gap - gap / 2),
        Alignment::Left | Alignment::None => (0, gap),
    };
    let mut out = vec![Span::raw(" ".repeat(before))];
    out.extend(line.spans);
    out.push(Span::raw(" ".repeat(after)));
    out
}

fn separator(widths: &[usize]) -> Line<'static> {
    Line::styled(
        widths
            .iter()
            .map(|w| "─".repeat(*w))
            .collect::<Vec<_>>()
            .join("─┼─"),
        Style::new().fg(DIM),
    )
}

pub fn render(blocks: &[Block], width: usize) -> Rendered {
    let mut rendered = render_linked(blocks, width);
    for span in rendered.lines.iter_mut().flat_map(|l| l.spans.iter_mut()) {
        span.style.underline_color = None;
    }
    rendered
}

/// Like `render`, with each piece of text that opens a target tagged in its underline colour,
/// for `hyperlinks` to find on screen.
pub fn render_linked(blocks: &[Block], width: usize) -> Rendered {
    let width = width.max(8);
    let mut lines: Vec<Line<'static>> = vec![];
    let mut ranges = vec![];
    let mut table = Table::default();
    let mut shown: Option<usize> = None;
    for (i, b) in blocks.iter().enumerate() {
        let previous = shown.replace(i);
        let indent = if matches!(b.kind, Kind::Item(_)) {
            0
        } else {
            2 * b.depth
        };
        let inner = width.saturating_sub(indent).max(8);
        let row = |k: &Kind| matches!(k, Kind::Row { header: false, .. });
        if previous.is_some_and(|p| !joins_previous(&blocks[p].kind, &b.kind)) {
            lines.push(Line::default());
        } else if i > 0 && table.ruled && row(&blocks[i - 1].kind) && row(&b.kind) {
            lines.push(indented(separator(&table.widths), indent));
        }
        if matches!(b.kind, Kind::Row { .. })
            && (i == 0 || !matches!(blocks[i - 1].kind, Kind::Row { .. }))
        {
            table = table_at(blocks, i, inner);
        }
        let start = lines.len();
        lines.extend(
            render_block(b, inner, &table)
                .into_iter()
                .map(|l| indented(tagged(l, i), indent)),
        );
        ranges.push((start, lines.len()));
    }
    Rendered { lines, ranges }
}

fn tagged(mut line: Line<'static>, block: usize) -> Line<'static> {
    for span in &mut line.spans {
        if let Some(Color::Rgb(0, 0, t)) = span.style.underline_color {
            span.style.underline_color = u16::try_from(block)
                .ok()
                .map(|b| Color::Rgb((b >> 8) as u8, b as u8, t));
        }
    }
    line
}

/// Turns the tagged text `render_linked` drew into terminal hyperlinks (OSC 8) to the target
/// each piece opens, so a terminal that knows them opens it on a click; with `emit` off it only
/// removes the tags.
pub fn hyperlinks(buf: &mut Buffer, area: Rect, blocks: &[Block], emit: bool) {
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            let cell = &mut buf[(x, y)];
            let mut step = 1;
            if let Color::Rgb(hi, lo, t) = cell.underline_color {
                cell.underline_color = Color::Reset;
                let url = blocks
                    .get(usize::from(hi) << 8 | usize::from(lo))
                    .and_then(|b| b.targets.get(usize::from(t)))
                    .filter(|t| emit && t.stored().is_none() && t.openable())
                    .map(|t| t.url.clone());
                let symbol = cell.symbol().to_string();
                let width = str_width(&symbol).max(1);
                if let (Some(url), Some(forced)) = (url, std::num::NonZeroU16::new(width as u16)) {
                    cell.set_symbol(&format!("\x1b]8;;{url}\x1b\\{symbol}\x1b]8;;\x1b\\"));
                    cell.set_diff_option(CellDiffOption::ForcedWidth(forced));
                }
                step = width as u16;
            }
            for k in 1..step {
                if x + k < area.right() {
                    let hidden = &mut buf[(x + k, y)];
                    if matches!(hidden.underline_color, Color::Rgb(..)) {
                        hidden.underline_color = Color::Reset;
                    }
                }
            }
            x += step;
        }
    }
}

fn indented(line: Line<'static>, indent: usize) -> Line<'static> {
    if indent == 0 {
        return line;
    }
    let mut spans = vec![Span::raw(" ".repeat(indent))];
    spans.extend(line.spans);
    Line::from(spans).style(line.style)
}

/// A table too wide for the screen reads as one record per row, each cell under its column name.
fn record(cs: &[Text], header: Option<&[String]>, width: usize) -> Vec<Line<'static>> {
    let mut out = vec![];
    for (i, c) in cs.iter().enumerate() {
        let lead = if i == 0 { "▸ " } else { "  " };
        let mut first = vec![Span::styled(lead, Style::new().fg(ACCENT))];
        if let Some(name) = header
            .and_then(|h| h.get(i))
            .filter(|n| !n.trim().is_empty())
        {
            first.push(Span::styled(
                format!("{name}: "),
                Style::new().fg(DIM).add_modifier(Modifier::BOLD),
            ));
        }
        out.extend(wrap(
            spans(c, Style::new(), false),
            width,
            first,
            vec![Span::raw("    ")],
        ));
    }
    out
}

fn wrap_text(
    b: &Block,
    base: Style,
    width: usize,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    b.lines
        .iter()
        .enumerate()
        .flat_map(|(k, l)| {
            wrap(
                spans(l, base, true),
                width,
                if k == 0 { first.clone() } else { rest.clone() },
                rest.clone(),
            )
        })
        .collect()
}

fn render_block(b: &Block, width: usize, table: &Table) -> Vec<Line<'static>> {
    match &b.kind {
        Kind::Heading(level) => {
            let style = match level {
                1 => title_text().add_modifier(Modifier::UNDERLINED),
                2 => title_text(),
                _ => Style::new().add_modifier(Modifier::BOLD),
            };
            wrap_text(b, style, width, vec![], vec![])
        }
        Kind::Para => wrap_text(b, Style::new(), width, vec![], vec![]),
        Kind::Item(marker) => {
            let indent = "  ".repeat(b.depth);
            let color = if marker.ends_with('.') { ACCENT } else { DIM };
            let first = vec![
                Span::raw(indent.clone()),
                Span::styled(format!("{marker} "), Style::new().fg(color)),
            ];
            let rest = vec![Span::raw(format!(
                "{indent}{}",
                " ".repeat(str_width(marker) + 1)
            ))];
            wrap_text(b, Style::new(), width, first, rest)
        }
        Kind::Quote => {
            let bar = || vec![Span::styled("▎ ", Style::new().fg(DIM))];
            wrap_text(
                b,
                Style::new().fg(TEXT).add_modifier(Modifier::ITALIC),
                width,
                bar(),
                bar(),
            )
        }
        Kind::Code(lang) => {
            let prefix = Span::styled("│ ", Style::new().fg(DIM));
            let mut out: Vec<Line<'static>> = lang
                .iter()
                .map(|l| Line::styled(truncate(l, width), Style::new().fg(DIM)))
                .collect();
            let lines = if b.lines.is_empty() {
                vec![String::new()]
            } else {
                b.lines.iter().map(|l| plain(l)).collect()
            };
            if lang.as_deref().is_some_and(|l| l.eq_ignore_ascii_case("mermaid")) {
                match mermaid::draw(&lines.join("\n"), width.saturating_sub(2)) {
                    Ok(diagram) => {
                        out.extend(diagram.spans(Style::new().fg(CODE)).map(|spans| prefixed(&prefix, spans)));
                        return out;
                    }
                    Err(refusal) => out.extend(wrap(
                        vec![Span::styled(
                            refusal.notice(),
                            Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
                        )],
                        width,
                        vec![],
                        vec![],
                    )),
                }
            }
            out.extend(
                lines
                    .iter()
                    .flat_map(|l| hard_wrap(l, width, prefix.clone(), Style::new().fg(CODE))),
            );
            out
        }
        Kind::Row { header, aligns } => {
            if table.mode == Mode::Records || table.widths.len() < b.lines.len() {
                return match (header, table.header.as_deref()) {
                    (true, Some(_)) => vec![],
                    (_, names) => record(&b.lines, names, width),
                };
            }
            let base = if *header {
                Style::new().add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            let mut cells = row_cells(b, &table.widths, base);
            let height = cells.iter().map(Vec::len).max().unwrap_or(1);
            let mut out = vec![];
            for k in 0..height {
                let mut spans = vec![];
                for (i, w) in table.widths.iter().enumerate() {
                    if i > 0 {
                        spans.push(Span::styled(" │ ", Style::new().fg(DIM)));
                    }
                    let line = cells
                        .get_mut(i)
                        .and_then(|c| c.get_mut(k))
                        .map(std::mem::take)
                        .unwrap_or_default();
                    spans.extend(pad(
                        line,
                        *w,
                        aligns.get(i).copied().unwrap_or(Alignment::None),
                    ));
                }
                out.push(Line::from(spans));
            }
            if *header {
                out.push(separator(&table.widths));
            }
            out
        }
        // The pane's scroll bar draws over the last column, so nothing is aligned against it.
        Kind::Frame { right } => vec![frame_line(&b.plain(), right.as_deref(), width.saturating_sub(1))],
        Kind::Head { glyph, right } => {
            let width = width.saturating_sub(1);
            let first = vec![Span::styled(format!("{glyph} "), Style::new().fg(ACCENT))];
            let rest = vec![Span::raw("  ")];
            let title = b.plain();
            let used = str_width(glyph) + 1 + str_width(&title);
            let mut out = wrap_text(b, Style::new().add_modifier(Modifier::BOLD), width, first, rest);
            let mut words = vec![];
            for (word, color) in right {
                if !words.is_empty() {
                    words.push(Span::styled(" · ", Style::new().fg(DIM)));
                }
                words.push(Span::styled(word.clone(), Style::new().fg(*color)));
            }
            let side = words.iter().map(|span| str_width(&span.content)).sum();
            match out.last_mut() {
                Some(line) if out_fits(used, side, width) => {
                    line.spans.push(Span::raw(" ".repeat(width - used - side)));
                    line.spans.extend(words);
                }
                _ if !words.is_empty() => out.extend(wrap(words, width, vec![Span::raw("  ")], vec![Span::raw("  ")])),
                _ => {}
            }
            out
        }
        Kind::Lane { label, width: column } => {
            let column = usize::from(*column);
            let pad = " ".repeat(column.saturating_sub(str_width(label)) + 2);
            let first = vec![Span::styled(format!("{label}{pad}"), Style::new().fg(Color::Cyan))];
            let rest = vec![Span::raw(" ".repeat(column + 2))];
            wrap_text(b, Style::new(), width, first, rest)
        }
        Kind::Toned(color) => wrap_text(b, Style::new().fg(*color), width, vec![], vec![]),
        Kind::Choice { key, color } => {
            let cap = Span::styled(format!(" {key} "), Style::new().fg(Color::Black).bg(*color).add_modifier(Modifier::BOLD));
            let hang = vec![Span::raw("    ")];
            let mut lines = b.lines.iter().map(|line| one_line(&plain(line)));
            let label = lines.next().unwrap_or_default();
            let mut out = wrap(inline(&label, Style::new().add_modifier(Modifier::BOLD)), width, vec![cap, Span::raw(" ")], hang.clone());
            for description in lines {
                out.extend(wrap(inline(&description, Style::new().fg(DIM)), width, hang.clone(), hang.clone()));
            }
            out
        }
        Kind::Diagram | Kind::Listed(_) => {
            let source = b.lines.iter().map(|l| plain(l)).collect::<Vec<_>>();
            let prefix = Span::styled("│ ", Style::new().fg(DIM));
            let mut out = vec![];
            let draw = if matches!(b.kind, Kind::Listed(_)) { mermaid::draw_folded } else { mermaid::draw };
            match draw(&source.join("\n"), width.saturating_sub(2)) {
                Ok(diagram) => out.extend(diagram.spans(Style::new().fg(CODE)).map(|spans| prefixed(&prefix, spans))),
                Err(_) if let Kind::Listed(list) = &b.kind => {
                    let notice = tr!("The diagram doesn't fit here; this is what it shows", "El diagrama no cabe aquí; esto es lo que muestra");
                    out.extend(wrap(vec![Span::styled(notice, Style::new().fg(DIM).add_modifier(Modifier::ITALIC))], width, vec![], vec![]));
                    for line in list {
                        let said = line.trim_start();
                        let indent = " ".repeat(line.len() - said.len());
                        let first = vec![prefix.clone(), Span::raw(indent.clone())];
                        let rest = vec![prefix.clone(), Span::raw(format!("{indent}  "))];
                        out.extend(wrap(vec![Span::styled(said.to_owned(), Style::new().fg(CODE))], width, first, rest));
                    }
                }
                Err(refusal) => {
                    out.extend(wrap(vec![Span::styled(refusal.notice(), Style::new().fg(DIM).add_modifier(Modifier::ITALIC))], width, vec![], vec![]));
                    out.extend(source.iter().flat_map(|l| hard_wrap(l, width, prefix.clone(), Style::new().fg(CODE))));
                }
            }
            out
        }
        Kind::Rule => vec![Line::styled("─".repeat(width), Style::new().fg(DIM))],
        Kind::Image { shown, attached } => match shown {
            Shown::Written => wrap_text(b, Style::new(), width, vec![], vec![]),
            Shown::Note(note) => wrap(vec![Span::styled(note.clone(), Style::new().fg(DIM))], width, vec![], vec![]),
            Shown::Sized { rows, .. } => {
                let mut out = match attached {
                    Some(_) => wrap_text(b, Style::new().fg(DIM), width, vec![], vec![]),
                    None => vec![],
                };
                out.extend(std::iter::repeat_n(Line::default(), usize::from(*rows)));
                out
            }
        },
        Kind::Grid(grid) => grid_lines(grid, &b.targets, width),
        Kind::Label => {
            let text = b.plain();
            let head = format!("── {} ", truncate(&text, width.saturating_sub(4)));
            let fill = width.saturating_sub(str_width(&head));
            vec![Line::styled(
                format!("{head}{}", "─".repeat(fill)),
                Style::new().fg(Color::Cyan),
            )]
        }
    }
}

/// The lines each row of a drawn grid takes: its tallest image, or one line.
fn row_height(cells: &[Option<Shown>]) -> usize {
    cells.iter().map(|cell| match cell {
        Some(Shown::Sized { rows, .. }) => usize::from(*rows),
        _ => 1,
    }).max().unwrap_or(1)
}

fn grid_lines(grid: &Grid, targets: &[Target], width: usize) -> Vec<Line<'static>> {
    let Tiles::Drawn { label, column, cells } = &grid.tiles else {
        let mut out = render(&grid.table, width).lines;
        if grid.tiles == Tiles::Listed {
            out.extend(targets.iter().take(9).enumerate().map(|(i, target)| {
                Line::from(vec![
                    Span::styled(format!(" {} ", i + 1), Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
                    Span::raw(truncate(&format!("📷 {}", one_line(&target.label)), width.saturating_sub(3))),
                ])
            }));
        }
        return out;
    };
    let (label, column) = (usize::from(*label), usize::from(*column));
    let beside = |first: &str, texts: Vec<String>, first_style: Style, style: Style| {
        let mut spans = vec![Span::styled(padded(first, label), first_style)];
        for text in texts {
            spans.push(Span::raw(" ".repeat(GRID_GAP)));
            spans.push(Span::styled(padded(&text, column), style));
        }
        Line::from(spans)
    };
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let first = grid.header.first().map(String::as_str).unwrap_or_default();
    let mut out = vec![beside(first, grid.header.iter().skip(1).cloned().collect(), bold, bold)];
    for (index, (row, cells)) in grid.rows.iter().zip(cells).enumerate() {
        if index > 0 {
            out.push(Line::default());
        }
        let notes = cells.iter().map(|cell| match cell {
            Some(Shown::Note(note)) => note.clone(),
            _ => String::new(),
        }).collect();
        out.push(beside(&row.label, notes, Style::new(), Style::new().fg(DIM)));
        out.extend(std::iter::repeat_n(Line::default(), row_height(cells) - 1));
    }
    out
}

fn padded(text: &str, width: usize) -> String {
    let text = truncate(text, width);
    let gap = width.saturating_sub(str_width(&text));
    format!("{text}{}", " ".repeat(gap))
}

/// Where the images of rendered `blocks` go, in rows of `ranges`.
pub fn places(blocks: &[Block], ranges: &[(usize, usize)]) -> Vec<Place> {
    let mut out = vec![];
    for (block, &(start, end)) in blocks.iter().zip(ranges) {
        let indent = if matches!(block.kind, Kind::Item(_)) { 0 } else { 2 * block.depth };
        let indent = indent as u16;
        match &block.kind {
            Kind::Image { shown: Shown::Sized { cols, rows }, .. } => {
                let Some(target) = block.targets.first() else { continue };
                out.push(Place { line: end - usize::from(*rows), indent, x: indent, cols: *cols, rows: *rows, route: target.url.clone() });
            }
            Kind::Grid(grid) => {
                let Tiles::Drawn { label, column, cells } = &grid.tiles else { continue };
                let mut line = start + 1;
                for (row, shown) in grid.rows.iter().zip(cells) {
                    for (i, (cell, shown)) in row.cells.iter().zip(shown).enumerate() {
                        if let (Some(target), Some(Shown::Sized { cols, rows })) = (cell.and_then(|t| block.targets.get(t)), shown) {
                            let x = indent + label + (i as u16) * (column + GRID_GAP as u16) + GRID_GAP as u16;
                            out.push(Place { line, indent, x, cols: *cols, rows: *rows, route: target.url.clone() });
                        }
                    }
                    line += row_height(shown) + 1;
                }
            }
            _ => {}
        }
    }
    out
}

fn out_fits(used: usize, side: usize, width: usize) -> bool {
    side > 0 && used + side + 2 <= width
}

/// `┌ Title ──── right ┐`, or `└────┘` without a right side.
fn frame_line(title: &str, right: Option<&str>, width: usize) -> Line<'static> {
    let edge = Style::new().fg(DIM);
    let Some(right) = right else {
        return Line::styled(format!("└{}┘", "─".repeat(width.saturating_sub(2))), edge);
    };
    let right = truncate(right, width.saturating_sub(12));
    if right.is_empty() {
        let title = truncate(title, width.saturating_sub(6).max(4));
        let fill = width.saturating_sub(str_width(&title) + 4);
        return Line::from(vec![
            Span::styled("┌ ", edge),
            Span::styled(title, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {}┐", "─".repeat(fill)), edge),
        ]);
    }
    let room = width.saturating_sub(str_width(&right) + 7).max(4);
    let title = truncate(title, room);
    let fill = width.saturating_sub(str_width(&title) + str_width(&right) + 6);
    Line::from(vec![
        Span::styled("┌ ", edge),
        Span::styled(title, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {} ", "─".repeat(fill)), edge),
        Span::styled(right, edge),
        Span::styled(" ┐", edge),
    ])
}

pub fn feedback(comments: &[(String, String)], general: &str, author: &str) -> String {
    let mut out = format!("Comments from {author}:");
    for (i, (quote, text)) in comments.iter().enumerate() {
        let body = text
            .trim()
            .lines()
            .map(|l| format!("   {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        out.push_str(&format!(
            "\n\n{}. On \"{}\":\n{body}",
            i + 1,
            clip(quote, QUOTE_MAX)
        ));
    }
    let general = general.trim();
    if !general.is_empty() {
        out.push_str("\n\n");
        out.push_str(general);
    }
    out
}

#[cfg(test)]
mod corpus;

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.to_string()).collect()
    }

    fn rendered(md: &str, width: usize) -> Vec<String> {
        render(&parse(md), width)
            .lines
            .iter()
            .map(|l| text_of(l).trim_end().to_string())
            .collect()
    }

    #[test]
    fn parses_the_blocks_a_plan_is_made_of() {
        let md = "# Plan\n\nFirst paragraph\ncontinues here.\n\n- one\n  continues one\n- [x] two\n  1. nested\n\n```rust\nfn main() {}\n\n```\n\n> long\n> quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n";
        let b = parse(md);
        let kinds: Vec<(&Kind, usize)> = b.iter().map(|b| (&b.kind, b.depth)).collect();
        let row = |header| Kind::Row {
            header,
            aligns: vec![Alignment::None; 2],
        };
        assert_eq!(
            kinds,
            vec![
                (&Kind::Heading(1), 0),
                (&Kind::Para, 0),
                (&Kind::Item("•".into()), 0),
                (&Kind::Item("☑".into()), 0),
                (&Kind::Item("1.".into()), 1),
                (&Kind::Code(Some("rust".into())), 0),
                (&Kind::Quote, 0),
                (&row(true), 0),
                (&row(false), 0),
                (&Kind::Rule, 0),
            ]
        );
        assert_eq!(b[1].plain(), "First paragraph continues here.");
        assert_eq!(b[2].plain(), "one continues one");
        assert_eq!(
            b[5].lines.iter().map(|l| plain(l)).collect::<Vec<_>>(),
            vec!["fn main() {}".to_string(), String::new()]
        );
        assert_eq!(b[7].plain(), "a | b");
    }

    /// hive/aso-skills, 23 Sep: a three-column table with long cells showed as wrapped `a │ b │ c`.
    const WIDE: &str = "## Tabla\n\n| Lo que traen | ¿Lo tenemos? | ¿Cambia lo que haríamos? |\n|---|---|---|\n| **Fuente de datos = Appeeky** (API/MCP de pago, 8 $/mes) para volumen y rankings | No, y a propósito | **No.** Sin esa clave sus skills no tienen dato: recomiendan de memoria |\n| Fórmula de oportunidad | Parecido | **No.** Un número inventado ordena peor que un juicio explícito |\n";

    #[test]
    fn a_table_is_a_grid_then_a_wrapped_grid_then_one_record_per_row() {
        let wide = rendered(WIDE, 200);
        assert!(
            wide.iter()
                .any(|l| l.starts_with("Lo que traen") && l.contains(" │ ¿Lo tenemos?")),
            "{wide:#?}"
        );
        assert_eq!(
            wide.iter().filter(|l| l.contains("─┼─")).count(),
            1,
            "{wide:#?}"
        );

        let wrapped = rendered(WIDE, 60);
        assert!(wrapped.iter().all(|l| str_width(l) <= 60), "{wrapped:#?}");
        assert!(
            wrapped
                .iter()
                .any(|l| l.starts_with("Fuente de datos") && l.contains(" │ No, y a ")),
            "{wrapped:#?}"
        );
        assert_eq!(
            wrapped.iter().filter(|l| l.contains("─┼─")).count(),
            2,
            "header rule and one rule between the two rows: {wrapped:#?}"
        );

        let narrow = rendered(WIDE, 36);
        assert!(
            narrow
                .iter()
                .all(|l| !l.contains(" │ ") && str_width(l) <= 36),
            "{narrow:#?}"
        );
        let records: Vec<&String> = narrow.iter().filter(|l| l.starts_with("▸ ")).collect();
        assert_eq!(records.len(), 2, "{narrow:#?}");
        assert!(
            records[0].starts_with("▸ Lo que traen: Fuente de datos"),
            "{narrow:#?}"
        );
        assert!(
            narrow
                .iter()
                .any(|l| l.starts_with("  ¿Lo tenemos?: No, y a")),
            "{narrow:#?}"
        );
        assert!(
            narrow
                .iter()
                .any(|l| l.starts_with("  ¿Cambia lo que haríamos?: No.")),
            "{narrow:#?}"
        );
    }

    #[test]
    fn a_wide_table_with_an_empty_header_still_reads_row_by_row() {
        let narrow = rendered(
            "| | | |\n|---|---|---|\n| aaaaaaaaaaaa | bbbbbbbbbbbbbbbb | cccccccccccccc |\n",
            20,
        );
        assert_eq!(
            narrow.iter().filter(|l| l.starts_with("▸ ")).count(),
            1,
            "{narrow:#?}"
        );
        assert!(
            narrow
                .iter()
                .all(|l| !l.contains(" │ ") && !l.contains(": ")),
            "{narrow:#?}"
        );
    }

    #[test]
    fn cells_follow_the_alignment_of_the_separator_row() {
        let lines = rendered("| left | right | mid |\n|:--|--:|:-:|\n| a | b | c |\n", 40);
        assert_eq!(
            lines,
            vec![
                "left │ right │ mid",
                "─────┼───────┼────",
                "a    │     b │  c"
            ]
        );
    }

    #[test]
    fn inline_keeps_a_fields_styles_on_one_line_without_its_block_marks() {
        let spans = inline("## Done\n\n- **bold** and `code`\n1. *two*\n\n---\n\n> quoted", Style::new().fg(Color::Gray));
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "Done · bold and code · two · quoted");
        let style_of = |text: &str| spans.iter().find(|s| s.content == text).unwrap_or_else(|| panic!("{text} in {spans:?}")).style;
        assert!(style_of("bold").add_modifier.contains(Modifier::BOLD));
        assert!(style_of("two").add_modifier.contains(Modifier::ITALIC));
        assert_eq!(style_of("code").fg, Some(CODE));
        assert_eq!(style_of("Done").fg, Some(Color::Gray));
        assert!(inline("", Style::new()).is_empty());
    }

    #[test]
    fn inline_styles_become_span_styles() {
        let line = &render(
            &parse("**b** *i* ***bi*** ~~s~~ `c` [t](https://docs.rs/x)"),
            80,
        )
        .lines[0];
        let style_of = |text: &str| {
            line.spans
                .iter()
                .find(|s| s.content == text)
                .unwrap_or_else(|| panic!("{text} in {line:?}"))
                .style
        };
        let cases = [
            ("b", Modifier::BOLD),
            ("i", Modifier::ITALIC),
            ("bi", Modifier::BOLD | Modifier::ITALIC),
            ("s", Modifier::CROSSED_OUT),
            ("t", Modifier::UNDERLINED),
        ];
        for (text, m) in cases {
            assert!(
                style_of(text).add_modifier.contains(m),
                "{text}: {:?}",
                style_of(text)
            );
        }
        assert_eq!(style_of("c").fg, Some(CODE));
        assert_eq!(style_of("(docs.rs)").fg, Some(DIM));
    }

    #[test]
    fn a_link_shows_its_host_unless_the_text_already_is_the_url() {
        let cases = [
            (
                "[the guide](https://www.docs.rs/a?b)",
                "the guide (docs.rs)",
            ),
            ("<https://example.com>", "https://example.com"),
            ("[https://x.y](https://x.y)", "https://x.y"),
            ("[x.y](https://x.y/z)", "x.y"),
            ("[notes](notes.md)", "notes"),
            ("| a |\n|---|\n| [cell](https://x.y) |", "cell"),
        ];
        for (md, shown) in cases {
            let lines = rendered(md, 80);
            assert_eq!(lines.last().map(String::as_str), Some(shown), "{md}");
        }
    }

    fn targets(md: &str) -> Vec<Vec<(TargetKind, String, String)>> {
        parse(md)
            .into_iter()
            .map(|b| {
                b.targets
                    .into_iter()
                    .map(|t| (t.kind, t.url, t.label))
                    .collect()
            })
            .collect()
    }

    fn link(url: &str, label: &str) -> (TargetKind, String, String) {
        (TargetKind::Link, url.into(), label.into())
    }

    fn image(url: &str, label: &str) -> (TargetKind, String, String) {
        (TargetKind::Image, url.into(), label.into())
    }

    #[test]
    fn markdown_links_and_images_keep_what_they_open() {
        assert_eq!(
            targets("See [the guide](https://docs.rs/a) and <https://x.y>, ![shot](https://x.y/s.png) or <me@x.y>."),
            vec![vec![
                link("https://docs.rs/a", "the guide"),
                link("https://x.y", "https://x.y"),
                image("https://x.y/s.png", "shot"),
                link("mailto:me@x.y", "me@x.y"),
            ]]
        );
        assert_eq!(
            rendered("![shot](https://x.y/s.png) ![](https://x.y/logo.svg?v=2)", 80),
            vec!["📷 shot (x.y) 📷 logo.svg (x.y)"]
        );
    }

    #[test]
    fn an_image_in_a_table_cell_opens_like_a_loose_one() {
        let stored = format!("/files?path=files/images/{}.png", "a".repeat(64));
        let table = format!("| shot |\n|---|\n| ![paywall]({stored}) |");
        let loose = format!("![paywall]({stored})");
        let opened = |md: &str| -> Vec<Option<String>> {
            parse(md).iter().flat_map(|b| b.targets.iter()).map(|t| t.stored().map(str::to_owned)).collect()
        };
        assert_eq!(opened(&table), opened(&loose));
        assert_eq!(opened(&table), vec![Some(stored)]);
        assert_eq!(rendered(&table, 80).join(" ").split('─').next_back().map(str::trim), Some("📷 paywall"));
    }

    #[test]
    fn html_images_and_links_read_like_markdown_ones() {
        let cases = [
            (r#"<img src="https://x.y/a.png" alt="Logo" width=120>"#, "📷 Logo (x.y)"),
            (r#"<img width='120' alt='Logo' src='https://x.y/a.png'/>"#, "📷 Logo (x.y)"),
            ("<IMG ALT=Logo SRC=https://x.y/a.png>", "📷 Logo (x.y)"),
            (r#"Read <a href="https://x.y/docs">the docs</a> first."#, "Read the docs (x.y) first."),
        ];
        for (md, shown) in cases {
            assert_eq!(rendered(md, 80), vec![shown], "{md}");
            let expected = if md.contains("<a") {
                link("https://x.y/docs", "the docs")
            } else {
                image("https://x.y/a.png", "Logo")
            };
            assert_eq!(targets(md), vec![vec![expected]], "{md}");
        }
    }

    #[test]
    fn an_image_inside_a_link_opens_both_and_its_text_links_to_the_link() {
        let md = r#"<a href="https://ci.x/run"><img alt="build" src="https://img.x/b.svg"></a> and [![tests](https://img.x/t.svg)](https://ci.x/run)"#;
        assert_eq!(
            targets(md),
            vec![vec![
                link("https://ci.x/run", "build"),
                image("https://img.x/b.svg", "build"),
                image("https://img.x/t.svg", "tests"),
            ]]
        );
        assert_eq!(rendered(md, 80), vec!["📷 build (ci.x) and 📷 tests (ci.x)"]);
        let blocks = parse(md);
        let hrefs: Vec<(String, Option<u8>)> = blocks[0].lines[0]
            .iter()
            .filter(|r| !r.fmt.host)
            .map(|r| (r.text.clone(), r.fmt.href))
            .collect();
        assert_eq!(
            hrefs,
            vec![
                ("📷 ".into(), Some(0)),
                ("build".into(), Some(0)),
                (" and ".into(), None),
                ("📷 ".into(), Some(0)),
                ("tests".into(), Some(0)),
            ]
        );
    }

    #[test]
    fn layout_html_goes_and_a_block_of_only_layout_leaves_nothing() {
        let md = "<!-- badges -->\n\n<p align=\"center\">\n  <br/>\n</p>\n\n<div align=center>\n<img\n  src=\"https://x.y/w.png\"\n  alt=\"Wide\">\n</div>\n\n<details><summary>More</summary>\n\nBody\n\n</details>\n";
        assert_eq!(rendered(md, 80), vec!["📷 Wide (x.y)", "", "More", "", "Body"]);
        assert_eq!(targets(md)[0], vec![image("https://x.y/w.png", "Wide")]);
    }

    #[test]
    fn block_tags_and_br_break_lines_and_b_i_style_them() {
        let md = "<h1 align=center>Alondra</h1>\n<p>One<br>two <b>bold</b> <em>it</em> &amp; more</p>";
        assert_eq!(rendered(md, 80), vec!["Alondra", "One", "two bold it & more"]);
        let runs = &parse(md)[0].lines[2];
        assert!(runs.iter().any(|r| r.text == "bold" && r.fmt.bold));
        assert!(runs.iter().any(|r| r.text == "it" && r.fmt.italic));
    }

    #[test]
    fn html_indentation_and_line_breaks_read_as_single_spaces() {
        let md = "<p align=\"center\">\n  <a href=\"https://x.y/a\">Docs</a>   ·\n    <a href=\"https://z.w/b\">Code</a>\n</p>";
        assert_eq!(rendered(md, 80), vec!["Docs (x.y) · Code (z.w)"]);
    }

    #[test]
    fn picture_sources_give_way_to_their_image_and_unknown_tags_stay_text() {
        let md = "<picture>\n  <source srcset=\"https://x.y/dark.png\">\n  <img src=\"https://x.y/light.png\" alt=\"Diagram\">\n</picture>\n\nPress <kbd>v</kbd>, 3 < 4.\n\n<table><tr><td>x</td></tr></table>\n";
        assert_eq!(
            rendered(md, 80),
            vec![
                "📷 Diagram (x.y)",
                "",
                "Press <kbd>v</kbd>, 3 < 4.",
                "",
                "<table><tr><td>x</td></tr></table>",
            ]
        );
        assert_eq!(targets(md)[0], vec![image("https://x.y/light.png", "Diagram")]);
    }

    #[test]
    fn a_local_image_says_it_cannot_be_shown_here() {
        for (lang, expected) in [
            (crate::i18n::Lang::En, "📷 main screen (local image, not available here)"),
            (crate::i18n::Lang::Es, "📷 main screen (imagen local, no disponible aquí)"),
        ] {
            crate::i18n::set_for_this_thread(lang);
            assert_eq!(rendered("![main screen](docs/main.png)", 80), vec![expected]);
            let target = &parse("<img src=\"docs/main.png\">")[0].targets[0];
            assert!(target.local() && !target.openable());
            assert_eq!(target.label, "main.png");
        }
    }

    #[test]
    fn an_image_alondra_copied_shows_as_an_image_and_opens_from_the_daemon() {
        let route = format!("/files?path=files/images/{}.png", "a".repeat(64));
        for (lang, expected) in [(crate::i18n::Lang::En, "📷 image"), (crate::i18n::Lang::Es, "📷 imagen")] {
            crate::i18n::set_for_this_thread(lang);
            assert_eq!(rendered(&format!("![main screen]({route})"), 80), vec!["📷 main screen"]);
            assert_eq!(rendered(&format!("<img src=\"{route}\">"), 80), vec![expected]);
        }
        let target = &parse(&format!("![main screen]({route})"))[0].targets[0];
        assert!(!target.local() && target.openable());
        assert_eq!(target.stored(), Some(route.as_str()));
        let forged = &parse("![x](/files?path=/etc/hosts.png)")[0].targets[0];
        assert!(forged.stored().is_none() && !forged.openable());
    }

    #[test]
    fn only_web_and_mail_targets_open() {
        let open = |url: &str| {
            Target {
                kind: TargetKind::Link,
                url: url.into(),
                label: String::new(),
            }
            .openable()
        };
        assert!(open("https://x.y") && open("HTTP://x.y") && open("mailto:a@x.y"));
        assert!(!open("file:///etc/passwd") && !open("javascript:alert(1)") && !open("notes.md"));
        assert!(!open("https://x.y/\u{1b}]8;;evil"));
    }

    #[test]
    fn hyperlinks_wrap_each_linked_cell_and_untag_the_rest() {
        use ratatui::widgets::{Paragraph, Widget};
        let blocks = parse("Go [here](https://x.y/a) or [there](notes.md).");
        let lines = render_linked(&blocks, 40).lines;
        assert!(render(&blocks, 40).lines.iter().flat_map(|l| &l.spans).all(|s| s.style.underline_color.is_none()));
        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        Paragraph::new(lines.clone()).render(area, &mut buf);
        let mut plain = buf.clone();
        hyperlinks(&mut plain, area, &blocks, false);
        assert!(plain.content.iter().all(|c| c.underline_color == Color::Reset));
        assert_eq!(plain.content[3].symbol(), "h");
        hyperlinks(&mut buf, area, &blocks, true);
        let linked: Vec<usize> = (0..40).filter(|&x| buf.content[x].symbol().starts_with('\u{1b}')).collect();
        assert_eq!(linked, vec![3, 4, 5, 6]);
        assert_eq!(buf.content[3].symbol(), "\u{1b}]8;;https://x.y/a\u{1b}\\h\u{1b}]8;;\u{1b}\\");
        assert!(buf.content.iter().all(|c| c.underline_color == Color::Reset));
    }

    #[test]
    fn a_hard_break_starts_a_new_line_under_the_same_prefix() {
        assert_eq!(
            rendered("- one  \n  two\\\n  three", 40),
            vec!["• one", "  two", "  three"]
        );
        assert_eq!(parse("one  \ntwo")[0].quote(), "one two");
    }

    const FLOW: &str = "flowchart TD\n  A[Card arrives] --> B{Needs user?}\n  B -->|yes| C[Ask Alice]\n  B -->|no| D[Run node]\n  C --> E[Deliver result]\n  D --> E";

    const FLOW_DRAWN: &[&str] = &[
        "         ┌──────────────┐",
        "         │ Card arrives │",
        "         └──────────────┘",
        "                 │",
        "                 │",
        "                 │",
        "                 │",
        "                 ▼",
        "          ┌─────────────┐",
        "          < Needs user? >",
        "          └─────────────┘",
        "      ┌────┘           └───┐",
        "      │                    │",
        "     yes                  no",
        "      │                    │",
        "      │                    │",
        "      │                    │",
        "      │                    │",
        "      │                    │",
        "      ▼                    ▼",
        "┌───────────┐        ┌──────────┐",
        "│ Ask Alice │        │ Run node │",
        "└───────────┘        └──────────┘",
        "        │                │",
        "        └┐              ┌┘",
        "         │              │",
        "         │              │",
        "         ▼              ▼",
        "        ┌────────────────┐",
        "        │ Deliver result │",
        "        └────────────────┘",
    ];

    const TOO_WIDE: &str = "flowchart LR\n  P[Prepare the release notes] --> R[Release] --> A[Build the archive] & B[Sign the binaries] & C[Run the smoke tests] & D[Rehearse the upgrade] & E[Publish the formula]";

    fn fenced(source: &str) -> String {
        format!("```mermaid\n{source}\n```")
    }

    fn framed(diagram: &[&str]) -> Vec<String> {
        std::iter::once("mermaid".to_string())
            .chain(diagram.iter().map(|l| format!("│ {l}").trim_end().to_string()))
            .collect()
    }

    fn shown_as_code(source: &str, notice: &str, width: usize) -> Vec<String> {
        let mut out = vec!["mermaid".to_string(), notice.to_string()];
        out.extend(rendered(&format!("```\n{source}\n```"), width));
        out
    }

    #[test]
    fn a_flowchart_draws_as_a_diagram_at_80_columns() {
        assert_eq!(rendered(&fenced(FLOW), 80), framed(FLOW_DRAWN));
    }

    #[test]
    fn a_sequence_diagram_draws_at_80_columns() {
        let source = "sequenceDiagram\n  participant TUI\n  participant Daemon\n  participant Node\n  TUI->>Daemon: open task\n  Daemon->>Node: start session\n  Node-->>Daemon: result ready\n  Daemon-->>TUI: show card";
        assert_eq!(
            rendered(&fenced(source), 80),
            framed(&[
                "┌─────┐           ┌────────┐           ┌──────┐",
                "│ TUI │           │ Daemon │           │ Node │",
                "└──┬──┘           └────┬───┘           └───┬──┘",
                "   │                   │                   │",
                "   │─open task────────>│                   │",
                "   │                   │                   │",
                "   │                   │─start session────>│",
                "   │                   │                   │",
                "   │                   │<┄result ready┄┄┄┄┄│",
                "   │                   │                   │",
                "   │<┄show card┄┄┄┄┄┄┄┄│                   │",
                "   │                   │                   │",
            ])
        );
    }

    #[test]
    fn a_state_diagram_draws_at_80_columns() {
        let source = "stateDiagram-v2\n  [*] --> Queued\n  Queued --> Working: capacity\n  Working --> Waiting: asks\n  Waiting --> Working: answered\n  Working --> [*]";
        assert_eq!(
            rendered(&fenced(source), 80),
            framed(&[
                "     ●",
                "",
                "     │",
                "     │",
                "     ▼",
                "╭────────╮",
                "│ Queued │",
                "╰────────╯",
                "     │",
                "     │",
                "     │",
                " capacity",
                "     │",
                "     ▼",
                "╭─────────╮",
                "│ Working │◄─────┐",
                "╰─────────╯      │",
                " │   └───┐       │",
                " │       │       │",
                " ▼       │   answered",
                "         │       │",
                "◉      asks      │",
                "     ┌───┘       │",
                "     │           │",
                "     │           │",
                "     ▼           │",
                "    ╭─────────╮──┘",
                "    │ Waiting │",
                "    ╰─────────╯",
            ])
        );
    }

    #[test]
    fn a_class_diagram_draws_at_80_columns() {
        let source = "classDiagram\n  class Task {\n    +String id\n    +close()\n  }\n  class Plan {\n    +Vec~Step~ steps\n  }\n  Task \"1\" --> \"1\" Plan";
        assert_eq!(
            rendered(&fenced(source), 80),
            framed(&[
                "   ┌────────────┐",
                "   │    Task    │",
                "   ├────────────┤",
                "   │ +String id │",
                "   ├────────────┤",
                "   │ +close()   │",
                "   └────────────┘",
                "        1 │",
                "          │",
                "        1 ▼",
                "┌──────────────────┐",
                "│       Plan       │",
                "├──────────────────┤",
                "│ +Vec~Step~ steps │",
                "├──────────────────┤",
                "└──────────────────┘",
            ])
        );
    }

    #[test]
    fn a_left_to_right_flowchart_that_does_not_fit_is_redrawn_top_down() {
        let source = FLOW.replacen("flowchart TD", "flowchart LR", 1);
        let narrow = rendered(&fenced(&source), 60);
        assert_eq!(narrow, framed(FLOW_DRAWN));
        assert!(narrow.iter().all(|l| str_width(l) <= 60));
        let wide = rendered(&fenced(&source), 120);
        assert_ne!(wide, narrow);
        assert!(wide.iter().any(|l| str_width(l) > 60));
        assert!(wide.iter().all(|l| str_width(l) <= 120));
    }

    #[test]
    fn a_diagram_that_does_not_fit_even_top_down_shows_its_code_with_a_notice() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        assert_eq!(
            rendered(&fenced(TOO_WIDE), 80),
            shown_as_code(TOO_WIDE, "The diagram doesn't fit this width; widen the window", 80)
        );
    }

    #[test]
    fn invalid_syntax_shows_its_code_with_the_line_of_the_error() {
        let source = "flowchart TD\n  A -->\n  B[[[ -->";
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        assert_eq!(
            rendered(&fenced(source), 80),
            shown_as_code(source, "This diagram has an error on line 2; showing its code", 80)
        );
        crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
        assert_eq!(
            rendered(&fenced(source), 80),
            shown_as_code(source, "El diagrama tiene un error en la línea 2; se muestra su código", 80)
        );
    }

    #[test]
    fn pie_and_gantt_show_their_code_with_a_notice() {
        for source in ["pie\n  \"Done\" : 3\n  \"Left\" : 1", "gantt\n  title Release\n  section Build\n  Archive :a1, 2026-10-01, 2d"] {
            crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
            assert_eq!(
                rendered(&fenced(source), 80),
                shown_as_code(source, "This kind of diagram isn't drawn here yet", 80)
            );
            crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
            assert_eq!(
                rendered(&fenced(source), 80),
                shown_as_code(source, "Este tipo de diagrama aún no se dibuja aquí", 80)
            );
        }
    }

    #[test]
    fn more_than_a_hundred_nodes_show_their_code_with_a_notice() {
        let source = std::iter::once("flowchart TD".to_string())
            .chain((0..=100).map(|i| format!("  N{i}")))
            .collect::<Vec<_>>()
            .join("\n");
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        assert_eq!(
            rendered(&fenced(&source), 80),
            shown_as_code(&source, "Diagram too large to draw here", 80)
        );
        crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
        assert_eq!(rendered(&fenced(&source), 80)[1], "Diagrama demasiado grande para dibujarlo aquí");
        assert_eq!(rendered(&fenced(TOO_WIDE), 80)[1], "El diagrama no cabe en este ancho; amplía la ventana");
    }

    #[test]
    fn quoting_a_drawn_diagram_quotes_its_code() {
        let block = &parse(&fenced(FLOW))[0];
        assert!(block.commentable());
        assert_eq!(
            block.quote(),
            "flowchart TD A[Card arrives] --> B{Needs user?} B -->|yes| C[Ask Alice] B -->|no| D[Run node] C --> E[Deliver result] D --> E"
        );
    }

    #[test]
    fn the_mermaid_fixtures_draw_or_show_their_code() {
        let fixture = |name: &str| {
            let path = corpus::fixtures_dir().join(format!("{name}.md"));
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        };
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        let flow = rendered(&fixture("mermaid_flowchart"), 80);
        assert!(flow.iter().any(|l| l == "│          │ Card arrives │"), "{flow:#?}");
        let other = rendered(&fixture("mermaid_unsupported"), 80);
        assert!(other.iter().any(|l| l == "This kind of diagram isn't drawn here yet"), "{other:#?}");
        assert!(other.iter().any(|l| l == "│ pie title Where the time goes"), "{other:#?}");
    }

    #[test]
    fn code_shows_its_language_above_it() {
        assert_eq!(rendered("```bash\nls\n```", 40), vec!["bash", "│ ls"]);
    }

    #[test]
    fn quote_drops_markdown_and_stops_at_200_chars() {
        let b = parse("Use **`cargo`** and [the guide](https://x.y) *now*.");
        assert_eq!(b[0].plain(), "Use cargo and the guide now.");
        let long = parse(&"word ".repeat(60))[0].quote();
        assert_eq!(long.chars().count(), QUOTE_MAX);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn snake_case_and_lone_asterisks_stay_literal() {
        assert_eq!(
            parse("my_var_x and 2 * 3 * 4")[0].plain(),
            "my_var_x and 2 * 3 * 4"
        );
        assert_eq!(parse(r"52\. two \*not\*")[0].plain(), "52. two *not*");
    }

    #[test]
    fn feedback_has_the_exact_format_the_nodes_expect() {
        let f = feedback(
            &[
                ("Step 2".into(), "Do it before\nstep 1".into()),
                ("Table".into(), "Not needed".into()),
            ],
            "Otherwise, fine.",
            "Ana",
        );
        assert_eq!(
            f,
            "Comments from Ana:\n\n1. On \"Step 2\":\n   Do it before\n   step 1\n\n2. On \"Table\":\n   Not needed\n\nOtherwise, fine."
        );
        assert_eq!(
            feedback(&[], "  Just this  ", "Ana"),
            "Comments from Ana:\n\nJust this"
        );
    }

    #[test]
    fn wrap_respects_width_prefixes_and_long_words() {
        let lines = wrap(
            vec![Span::raw(
                "one two three four supercalifragilisticexpialidocious",
            )],
            12,
            vec![Span::raw("• ")],
            vec![Span::raw("  ")],
        );
        for l in &lines {
            assert!(l.width() <= 12, "{:?}", text_of(l));
        }
        assert_eq!(text_of(&lines[0]), "• one two");
        assert!(text_of(&lines[1]).starts_with("  three"));
    }

    fn wrapped(spans: Vec<Span<'static>>, width: usize) -> Vec<String> {
        wrap(spans, width, vec![], vec![]).iter().map(text_of).collect()
    }

    #[test]
    fn wrap_moves_a_path_whole_to_the_next_line() {
        let path = "/Users/me/Projects/app/t-sec-web-audit.md";
        let lines = wrapped(vec![Span::raw(format!("Report saved at {path} today"))], 50);
        assert_eq!(lines, vec!["Report saved at".to_owned(), format!("{path} today")]);
    }

    #[test]
    fn wrap_keeps_punctuation_with_a_styled_word() {
        let code = Style::new().bold();
        let lines = wrapped(
            vec![
                Span::raw("see the file "),
                Span::styled("t-sec-web.md", code),
                Span::raw(", then"),
            ],
            24,
        );
        assert_eq!(lines, vec!["see the file".to_owned(), "t-sec-web.md, then".to_owned()]);
    }

    #[test]
    fn wrap_breaks_a_path_wider_than_the_line_only_after_a_separator() {
        let lines = wrapped(vec![Span::raw("/Users/someone/Projects/application/t-security-audit-report.md")], 24);
        assert_eq!(
            lines,
            vec![
                "/Users/someone/Projects/".to_owned(),
                "application/t-security-".to_owned(),
                "audit-report.md".to_owned(),
            ]
        );
    }

    #[test]
    fn ranges_cover_each_block_and_skip_the_gaps() {
        let blocks = parse("# T\n\none\n\n- a\n- b");
        let r = render(&blocks, 40);
        assert_eq!(r.ranges, vec![(0, 1), (2, 3), (4, 5), (5, 6)]);
        assert_eq!(r.lines.len(), 6);
    }

    #[test]
    fn truncate_counts_display_width() {
        assert_eq!(truncate("some words", 6), "some …");
        assert_eq!(truncate("📎📎📎", 5), "📎📎…");
        assert_eq!(truncate("short", 10), "short");
    }
}
