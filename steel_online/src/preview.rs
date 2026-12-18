//! The picture a shared link shows: a public race's (or organisation's) name, day and
//! organisers on Salg-O's colours — drawn as SVG here and rendered to PNG with `resvg`.
//!
//! Three shapes: **`og`** (1200×630), the one Facebook, Messenger, WhatsApp, Viber, Telegram,
//! Slack, Discord, LinkedIn and X show beside a link; and **`square`** (1080×1080) and
//! **`story`** (1080×1920), for Instagram, which shows no link previews in its feed and has to
//! be handed a picture. The fonts are the site's own, compiled in (OFL, `assets/fonts`), so a
//! server with no fonts installed draws the same picture.

use std::sync::LazyLock;

use resvg::{tiny_skia, usvg};

/// The site's mark, drawn at the top of every picture.
const LOGO: &str = include_str!("../../steel_ui/public/logo.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Og,
    Square,
    Story,
}

impl Shape {
    pub fn parse(name: Option<&str>) -> Self {
        match name {
            Some("square") => Self::Square,
            Some("story") => Self::Story,
            _ => Self::Og,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Og => "og",
            Self::Square => "square",
            Self::Story => "story",
        }
    }

    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Og => (1200, 630),
            Self::Square => (1080, 1080),
            Self::Story => (1080, 1920),
        }
    }
}

/// What goes on a picture.
#[derive(Debug, Clone, Default, Hash)]
pub struct Card {
    /// The big words: a race's or an organisation's name.
    pub title: String,
    /// The orange line under it: the day, or what an organisation is.
    pub line: Option<String>,
    /// The quieter line: who organises it.
    pub note: Option<String>,
    pub demo: bool,
    /// The address at the foot, `salg-o.hu`.
    pub host: String,
}

/// The two faces the card is drawn in, compiled in — loaded the first time text needs a font.
fn fonts() -> &'static usvg::FontdbResolver {
    static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
        usvg::FontdbResolver::new(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_font_data(include_bytes!("../assets/fonts/PlusJakartaSans-ExtraBold.ttf").to_vec());
            db.load_font_data(include_bytes!("../assets/fonts/PlusJakartaSans-Medium.ttf").to_vec());
            db
        })
    });
    &FONTS
}

fn parse(svg: &str) -> Result<usvg::Tree, usvg::Error> {
    usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers { font: fonts(), ..Default::default() })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `text` in lines of at most `width` characters, broken between words, at most `most`
/// lines — the last one cut with an ellipsis if the words ran on.
fn wrap(text: &str, width: usize, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let fits = current.is_empty() || current.chars().count() + 1 + word.chars().count() <= width;
        if fits {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.len() > most {
        lines.truncate(most);
        let last = lines.last_mut().expect("most > 0");
        let mut cut: String = last.chars().take(width.saturating_sub(1)).collect();
        cut = cut.trim_end().to_owned();
        cut.push('…');
        *last = cut;
    }
    // A single word longer than a line: cut it rather than draw past the edge.
    for line in &mut lines {
        if line.chars().count() > width + 1 {
            *line = line.chars().take(width.saturating_sub(1)).collect::<String>() + "…";
        }
    }
    lines
}

/// The picture as SVG.
pub fn svg(card: &Card, shape: Shape) -> String {
    let (w, h) = shape.size();
    let (w, h) = (w as f32, h as f32);
    let pad = w * 0.067;
    let mark = w * 0.065;

    // The name, as large as three lines allow.
    let room = w - 2.0 * pad;
    let mut size = match shape {
        Shape::Og => 76.0,
        Shape::Square => 92.0,
        Shape::Story => 104.0,
    };
    let line_size = w * 0.036;
    let note_size = w * 0.029;
    let foot = w * 0.026;
    let base = h - pad * 0.9;
    // Everything above the foot and below the mark is the name's, the day's and the note's.
    let ceiling = pad + mark + h * 0.06;
    let floor = match shape {
        Shape::Og => base - foot * 2.2,
        _ => base - foot * 4.5,
    };
    let block_of = |lines: usize, size: f32| {
        (lines as f32 - 1.0) * size * 1.12
            + size
            + card.line.as_ref().map_or(0.0, |_| line_size * 1.85)
            + card.note.as_ref().map_or(0.0, |_| note_size * 1.6)
    };
    let mut lines;
    loop {
        // Plus Jakarta Sans at 800 averages a little under 0.6 em a character.
        let per_line = (room / (size * 0.6)).floor().max(4.0) as usize;
        lines = wrap(&card.title, per_line, 3);
        let overflowing = lines.last().is_some_and(|l| l.ends_with('…'));
        let fits = block_of(lines.len(), size) <= floor - ceiling;
        if (!overflowing && fits) || size <= 40.0 {
            break;
        }
        size *= 0.9;
    }
    let leading = size * 1.12;
    let block = block_of(lines.len(), size);
    // The name sits where the eye lands: in the middle of its room on the wide card, a little
    // above the middle on the tall ones — never past the foot.
    let top = match shape {
        Shape::Og | Shape::Square => ceiling + (floor - ceiling - block) / 2.0,
        Shape::Story => (h * 0.4 - block / 2.0).max(ceiling),
    }
    .min(floor - block);

    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
<rect width="{w}" height="{h}" fill="#16120f"/>"##
    );
    // Contour lines, in the corner a map's would be: the sport, without saying it.
    let (cx, cy) = match shape {
        Shape::Og => (w * 0.9, h * 0.12),
        _ => (w * 0.92, h * 0.1),
    };
    for ring in 1..=9 {
        let r = ring as f32 * w * 0.055;
        out.push_str(&format!(
            r##"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}" fill="none" stroke="#ff7a00" stroke-opacity="{}" stroke-width="3" transform="rotate(-18 {cx} {cy})"/>"##,
            r * 1.25,
            r,
            0.26 - ring as f32 * 0.022
        ));
    }
    // The mark and the name of the site.
    let logo = LOGO.replacen("<svg ", &format!(r#"<svg x="{pad}" y="{pad}" width="{mark}" height="{mark}" "#), 1);
    out.push_str(&logo);
    out.push_str(&format!(
        r##"<text x="{}" y="{}" font-family="Plus Jakarta Sans" font-weight="800" font-size="{}" fill="#ffffff">Salg-O</text>"##,
        pad + mark * 1.25,
        pad + mark * 0.7,
        mark * 0.55
    ));
    if card.demo {
        let bw = w * 0.11;
        let bh = mark * 0.62;
        let bx = w - pad - bw;
        let by = pad + (mark - bh) / 2.0;
        out.push_str(&format!(
            r##"<rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="{}" fill="#7c3aed"/><text x="{}" y="{}" text-anchor="middle" font-family="Plus Jakarta Sans" font-weight="800" font-size="{}" fill="#ffffff">DEMÓ</text>"##,
            bh / 2.0,
            bx + bw / 2.0,
            by + bh * 0.68,
            bh * 0.5
        ));
    }

    let mut y = top + size;
    for line in &lines {
        out.push_str(&format!(
            r##"<text x="{pad}" y="{y}" font-family="Plus Jakarta Sans" font-weight="800" font-size="{size}" fill="#ffffff">{}</text>"##,
            escape(line)
        ));
        y += leading;
    }
    y -= leading;
    if let Some(line) = &card.line {
        y += line_size * 1.85;
        out.push_str(&format!(
            r##"<text x="{pad}" y="{y}" font-family="Plus Jakarta Sans" font-weight="800" font-size="{line_size}" fill="#ff8a1f">{}</text>"##,
            escape(line)
        ));
    }
    if let Some(note) = &card.note {
        y += note_size * 1.6;
        let most = (room / (note_size * 0.55)) as usize;
        let note = wrap(note, most, 1).into_iter().next().unwrap_or_default();
        out.push_str(&format!(
            r##"<text x="{pad}" y="{y}" font-family="Plus Jakarta Sans" font-weight="500" font-size="{note_size}" fill="#d6d3d1">{}</text>"##,
            escape(&note)
        ));
    }

    // The foot: what is there, and where.
    out.push_str(&format!(
        r##"<text x="{pad}" y="{base}" font-family="Plus Jakarta Sans" font-weight="500" font-size="{foot}" fill="#a8a29e">Eredmények · Rajtlisták · Részidők</text>"##
    ));
    if shape == Shape::Og {
        out.push_str(&format!(
            r##"<text x="{}" y="{base}" text-anchor="end" font-family="Plus Jakarta Sans" font-weight="800" font-size="{foot}" fill="#ff8a1f">{}</text>"##,
            w - pad,
            escape(&card.host)
        ));
    } else {
        out.push_str(&format!(
            r##"<text x="{pad}" y="{}" font-family="Plus Jakarta Sans" font-weight="800" font-size="{}" fill="#ff8a1f">{}</text>"##,
            base - foot * 1.8,
            foot * 1.3,
            escape(&card.host)
        ));
    }
    out.push_str(&format!(r##"<rect y="{}" width="{w}" height="{}" fill="#ff7a00"/>"##, h - w * 0.012, w * 0.012));
    out.push_str("</svg>");
    out
}

/// The picture as PNG.
pub fn png(card: &Card, shape: Shape) -> anyhow::Result<Vec<u8>> {
    let tree = parse(&svg(card, shape))?;
    let (w, h) = shape.size();
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("no {w}×{h} canvas"))?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    Ok(pixmap.encode_png()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(title: &str) -> Card {
        Card {
            title: title.into(),
            line: Some("2026. augusztus 19. – 2026. augusztus 21.".into()),
            note: Some("Rendező: Salgótarjáni Dornyay SE".into()),
            demo: true,
            host: "salg-o.hu".into(),
        }
    }

    #[test]
    fn every_shape_renders_to_a_png_of_its_size() {
        for shape in [Shape::Og, Shape::Square, Shape::Story] {
            let bytes = png(&card("Salgó Kupa 2026 – Őszi Ünnepi Futás"), shape).unwrap();
            assert_eq!(&bytes[1..4], b"PNG");
            // Width and height are the first two numbers of the IHDR chunk.
            let (w, h) = shape.size();
            assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), w);
            assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), h);
            assert!(bytes.len() < 400_000, "WhatsApp drops pictures much over 300 KB: {}", bytes.len());
        }
    }

    #[test]
    fn a_long_name_wraps_to_three_lines_at_most() {
        let lines = wrap("Ez egy nagyon hosszú nevű tájfutóverseny amelyet sehogy sem lehet egy sorba írni és még tovább tart", 20, 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[2].ends_with('…'));
        assert!(lines.iter().all(|l| l.chars().count() <= 21), "{lines:?}");
    }

    #[test]
    fn markup_in_a_name_is_drawn_not_obeyed() {
        let svg = svg(&card("<script>&</script>"), Shape::Og);
        assert!(svg.contains("&lt;script&gt;&amp;&lt;/script&gt;"));
        assert!(parse(&svg).is_ok());
    }
}
