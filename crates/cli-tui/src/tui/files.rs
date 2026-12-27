//! What a stored attachment holds once it is loaded: text to read, an image to draw, or bytes
//! the TUI cannot show and leaves to the Mac's default app.

use std::sync::Arc;

use alondra_view_model::{Attachment, AttachmentKind};

#[derive(Clone)]
pub enum FileBody {
    Text(String),
    /// `pixels` is the file's own size, which a kept image may be smaller than.
    Image { image: Arc<image::DynamicImage>, pixels: (u32, u32) },
    Binary { bytes: usize },
}

impl FileBody {
    pub fn classify(bytes: Vec<u8>) -> Self {
        if let Ok(format) = image::guess_format(&bytes)
            && let Ok(img) = image::load_from_memory_with_format(&bytes, format)
        {
            let pixels = (img.width(), img.height());
            return FileBody::Image { image: Arc::new(img), pixels };
        }
        let size = bytes.len();
        match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => FileBody::Text(text),
            _ => FileBody::Binary { bytes: size },
        }
    }
}

// implements: node-content/terminal/attachment-opens-or-shows
/// Types the Mac only shows: a viewer, a player or a text editor, never an app that runs what
/// the file says.
const VIEWED: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tiff", "bmp", "pdf", "txt", "md", "log", "csv", "json", "mp4", "mov",
    "m4v", "mp3", "m4a", "wav",
];

/// Whether an attachment of this name opens with the Mac's app for it; any other is only shown
/// in the Finder.
pub fn opens_in_its_app(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| VIEWED.contains(&extension.to_ascii_lowercase().as_str()))
}

/// A terminal graphics protocol that draws the image itself. Half-blocks only approximate it in
/// coloured cells, so a terminal that has nothing better shows the attachment's line instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Graphics {
    Kitty,
    Iterm2,
    Sixel,
}

pub fn graphics(protocol: ratatui_image::picker::ProtocolType) -> Option<Graphics> {
    use ratatui_image::picker::ProtocolType;
    match protocol {
        ProtocolType::Kitty => Some(Graphics::Kitty),
        ProtocolType::Iterm2 => Some(Graphics::Iterm2),
        ProtocolType::Sixel => Some(Graphics::Sixel),
        ProtocolType::Halfblocks => None,
    }
}

/// Whether the reader reads the attachment as it opens: an image to draw or a text to read.
/// A video or another file is only downloaded when the user opens it.
pub fn read_up_front(kind: Option<AttachmentKind>) -> bool {
    !matches!(kind, Some(AttachmentKind::Video | AttachmentKind::Binary))
}

pub fn glyph(kind: Option<AttachmentKind>) -> &'static str {
    match kind {
        Some(AttachmentKind::Image) => "📷",
        Some(AttachmentKind::Video) => "🎬",
        Some(AttachmentKind::Text) => "📄",
        Some(AttachmentKind::Binary) | None => "📎",
    }
}

pub fn kind_name(kind: AttachmentKind) -> &'static str {
    match kind {
        AttachmentKind::Image => tr!("Image", "Imagen"),
        AttachmentKind::Video => tr!("Video", "Vídeo"),
        AttachmentKind::Text => tr!("Text", "Texto"),
        AttachmentKind::Binary => tr!("File", "Fichero"),
    }
}

/// The attachment as one line of the card: glyph, name, kind and size.
pub fn attachment_line(attachment: &Attachment) -> String {
    let (glyph, name, kind) = (glyph(Some(attachment.kind)), &attachment.name, kind_name(attachment.kind));
    let size = size(attachment.size as usize);
    format!("{glyph} {name} · {kind} · {size}")
}

/// What stands in for an attachment the reader leaves to the Mac until the user opens it.
pub fn not_read(name: &str, kind: Option<AttachmentKind>, bytes: Option<u64>) -> String {
    let kind = kind_name(kind.unwrap_or(AttachmentKind::Binary));
    let size = bytes.map(|b| format!(" · {}", size(b as usize))).unwrap_or_default();
    if opens_in_its_app(name) {
        trf!(
            "{kind}{size} · o downloads it and opens it with its app",
            "{kind}{size} · o lo baja y lo abre con su aplicación"
        )
    } else {
        trf!("{kind}{size} · o downloads it and shows it in the Finder", "{kind}{size} · o lo baja y lo muestra en el Finder")
    }
}

/// What stands in for a file that is not text: its kind, size, and the key that opens it.
pub fn not_text(name: &str, body: &FileBody, bytes: Option<u64>) -> String {
    match body {
        FileBody::Image { pixels, .. } => image_caption(*pixels, bytes),
        FileBody::Binary { bytes } => {
            let s = size(*bytes);
            if opens_in_its_app(name) {
                trf!("Binary file, {s} · o opens it with its app", "Fichero binario, {s} · o lo abre con su aplicación")
            } else {
                trf!("Binary file, {s} · o shows it in the Finder", "Fichero binario, {s} · o lo muestra en el Finder")
            }
        }
        FileBody::Text(_) => String::new(),
    }
}

/// What an attached image says: its pixels, its size and the key that opens it.
pub fn image_caption((w, h): (u32, u32), bytes: Option<u64>) -> String {
    let size = bytes.map(|b| format!(" · {}", size(b as usize))).unwrap_or_default();
    trf!(
        "Image {w}×{h}{size} · o opens it in Preview",
        "Imagen {w}×{h}{size} · o la abre en Vista Previa"
    )
}

/// "12 KB", "3.4 MB".
pub fn size(bytes: usize) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{} KB", b / 1024),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

#[cfg(test)]
pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 40) as u8, (y * 40) as u8, 200])
    });
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: node-content/terminal/attachment-opens-or-shows [unit]
    #[test]
    fn only_a_type_the_mac_only_shows_opens_with_its_app() {
        for shown in ["Notes.terminal", "Link.webloc", "Link.inetloc", "Doc.fileloc", "x.command", "page.html", "pic.svg", "a.png.", "a.png ", "no-extension", "Tool.app", "build.zip"] {
            assert!(!opens_in_its_app(shown), "{shown} opens");
        }
        for opened in ["shot.png", "Shot.PNG", "doc.pdf", "notes.txt", "clip.mov", &format!("{}.png", "b".repeat(64))] {
            assert!(opens_in_its_app(opened), "{opened} does not open");
        }
    }

    // spec: node-content/terminal/attachment-opens-or-shows [unit]
    #[test]
    fn the_line_of_a_file_says_whether_it_opens_or_shows_in_the_finder() {
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        assert_eq!(not_read("clip.mov", Some(AttachmentKind::Video), Some(2048)), "Video · 2 KB · o downloads it and opens it with its app");
        let binary = FileBody::Binary { bytes: 2048 };
        assert_eq!(not_text("build.zip", &binary, None), "Binary file, 2 KB · o shows it in the Finder");
        assert_eq!(not_text("doc.pdf", &binary, None), "Binary file, 2 KB · o opens it with its app");
        assert!(not_read("build.zip", None, None).ends_with("shows it in the Finder"));
    }

    #[test]
    fn kitty_iterm2_and_sixel_draw_images_and_half_blocks_fall_back_to_the_line() {
        use ratatui_image::picker::ProtocolType;
        assert_eq!(graphics(ProtocolType::Kitty), Some(Graphics::Kitty));
        assert_eq!(graphics(ProtocolType::Iterm2), Some(Graphics::Iterm2));
        assert_eq!(graphics(ProtocolType::Sixel), Some(Graphics::Sixel));
        assert_eq!(graphics(ProtocolType::Halfblocks), None);
        assert_eq!(graphics(ratatui_image::picker::Picker::halfblocks().protocol_type()), None, "a terminal that does not answer");
    }

    #[test]
    fn an_attachment_is_read_as_text_drawn_as_an_image_or_left_as_bytes() {
        let cases: [(&str, Vec<u8>, &str); 5] = [
            (
                "markdown",
                "# Plan\n\nUna línea con tilde.".as_bytes().to_vec(),
                "text",
            ),
            ("a PNG", png(4, 3), "image"),
            (
                "a PDF",
                b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj".to_vec(),
                "binary",
            ),
            ("text with NUL", b"abc\0def".to_vec(), "binary"),
            (
                "a PNG header over garbage",
                b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRbroken".to_vec(),
                "binary",
            ),
        ];
        for (what, bytes, want) in cases {
            let got = match FileBody::classify(bytes) {
                FileBody::Text(_) => "text",
                FileBody::Image { .. } => "image",
                FileBody::Binary { .. } => "binary",
            };
            assert_eq!(got, want, "{what}");
        }
    }
}
