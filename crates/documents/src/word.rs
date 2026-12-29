//! A chat written as a Word file (.docx). The text comes from a model: whatever it holds, the
//! XML around it stays whole, and only links to the web and to mail addresses act.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Cursor, Write as _};

use markdown::{Align, Block, BlockKind, Item, Piece, Rich, Style};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Lengths are in twentieths of a point. The page is A4 with margins of an inch.
const TEXT_WIDTH: usize = 11906 - 2 * 1440;
/// How far a list or a quote moves its text to the right.
const STEP: usize = 360;
/// Text this far right would have no room left.
const MAX_INDENT: usize = STEP * 16;
/// Word's own limits: levels of a list, columns of a table, the length of a link.
const LEVELS: usize = 9;
const MAX_COLUMNS: usize = 63;
const MAX_LINK: usize = 2048;
/// The largest number Word starts a list with.
const MAX_START: u64 = 32_767;
/// Every list with bullets is this one; each numbered list is one of its own.
const BULLETS: usize = 1;

/// A message as it is written: its heading, lines about it, and its text.
#[derive(Debug, Clone)]
pub struct Section<'a> {
    pub heading: &'a str,
    pub notes: Vec<String>,
    pub text: Text<'a>,
}

#[derive(Debug, Clone, Copy)]
pub enum Text<'a> {
    /// As it was typed.
    Plain(&'a str),
    Markdown(&'a str),
}

/// The file with `title` and `sections` in it. `image` says that there was an image with this
/// description: images themselves are not written.
pub fn write_docx(
    title: &str,
    sections: &[Section<'_>],
    image: &dyn Fn(&str) -> String,
) -> io::Result<Vec<u8>> {
    let mut body = Body {
        xml: String::new(),
        links: Vec::new(),
        ids: HashMap::new(),
        starts: Vec::new(),
        image,
    };
    body.paragraph("Title", Place::default(), "", |b| b.run(title, &[]));
    for section in sections {
        body.paragraph("Heading1", Place::default(), "", |b| {
            b.run(section.heading, &[]);
        });
        for note in &section.notes {
            body.paragraph("", Place::default(), "", |b| b.run(note, &[&Style::Italic]));
        }
        match section.text {
            Text::Plain(text) => {
                for part in text.split("\n\n").map(|p| p.trim_matches('\n')) {
                    if !part.trim().is_empty() {
                        body.paragraph("", Place::default(), "", |b| b.run(part, &[]));
                    }
                }
            }
            Text::Markdown(text) => {
                for block in &markdown::parse(text).blocks {
                    body.block(block, Place::default());
                }
            }
        }
    }
    body.file()
}

/// Where a block is: how far right, how deep in lists, and whether in a quote.
#[derive(Debug, Clone, Copy, Default)]
struct Place {
    indent: usize,
    level: usize,
    quote: bool,
}

impl Place {
    fn inside(self) -> Self {
        Self {
            indent: (self.indent + STEP).min(MAX_INDENT),
            ..self
        }
    }
}

struct Body<'a> {
    xml: String,
    /// The addresses of the links, each once, and where each is in the list.
    links: Vec<String>,
    ids: HashMap<String, usize>,
    /// The level and the first number of each numbered list.
    starts: Vec<(usize, u64)>,
    image: &'a dyn Fn(&str) -> String,
}

impl Body<'_> {
    /// A paragraph in `style`, or in the plain one, with `more` of its properties.
    fn paragraph(
        &mut self,
        style: &str,
        place: Place,
        more: &str,
        content: impl FnOnce(&mut Self),
    ) {
        self.open(style, "", more, place.indent, 0);
        content(self);
        self.xml.push_str("</w:p>");
    }

    /// The start of a paragraph. Word reads the properties only in the order of its schema:
    /// the style, the list, borders and tabs (`more`), then the indent.
    fn open(&mut self, style: &str, list: &str, more: &str, indent: usize, hanging: usize) {
        self.xml.push_str("<w:p><w:pPr>");
        if !style.is_empty() {
            let _ = write!(self.xml, "<w:pStyle w:val=\"{style}\"/>");
        }
        self.xml.push_str(list);
        self.xml.push_str(more);
        if indent > 0 {
            let _ = write!(
                self.xml,
                "<w:ind w:left=\"{indent}\" w:hanging=\"{hanging}\"/>"
            );
        }
        self.xml.push_str("</w:pPr>");
    }

    fn block(&mut self, block: &Block, place: Place) {
        let quote = if place.quote { "Quote" } else { "" };
        match &block.kind {
            BlockKind::Heading { level, text, .. } => {
                // The first level is the message's own heading.
                let style = format!("Heading{}", level.clamp(&1, &6) + 1);
                self.paragraph(&style, place, "", |b| b.rich(text, &[]));
            }
            BlockKind::Paragraph(pieces) => {
                self.paragraph(quote, place, "", |b| b.pieces(pieces));
            }
            BlockKind::List { start, items } => self.list(*start, items, place),
            BlockKind::Quote(blocks) => {
                let place = Place {
                    quote: true,
                    ..place.inside()
                };
                for block in blocks {
                    self.block(block, place);
                }
            }
            BlockKind::Code { text, .. } => {
                self.paragraph("Code", place, "", |b| b.run(text, &[]));
            }
            BlockKind::Table { aligns, head, rows } => self.table(aligns, head, rows, place),
            BlockKind::Rule => {
                let line = "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" \
                            w:color=\"BFBFBF\"/></w:pBdr>";
                self.paragraph("", place, line, |_| {});
            }
        }
    }

    fn list(&mut self, start: Option<u64>, items: &[Item], place: Place) {
        let level = place.level.min(LEVELS - 1);
        let number = match start {
            Some(first) => {
                self.starts.push((level, first.min(MAX_START)));
                BULLETS + self.starts.len()
            }
            None => BULLETS,
        };
        let inside = Place {
            level: place.level + 1,
            ..place.inside()
        };
        let style = if place.quote { "Quote" } else { "" };
        for item in items {
            let (list, tab, mark) = match item.task {
                Some(done) => (
                    String::new(),
                    format!(
                        "<w:tabs><w:tab w:val=\"left\" w:pos=\"{}\"/></w:tabs>",
                        inside.indent
                    ),
                    if done { "\u{2611}\t" } else { "\u{2610}\t" },
                ),
                None => (
                    format!(
                        "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{number}\"/></w:numPr>"
                    ),
                    String::new(),
                    "",
                ),
            };
            self.open(style, &list, &tab, inside.indent, STEP);
            if !mark.is_empty() {
                self.run(mark, &[]);
            }
            let mut blocks = item.blocks.as_slice();
            if let Some((first, rest)) = blocks.split_first()
                && let BlockKind::Paragraph(pieces) = &first.kind
            {
                self.pieces(pieces);
                blocks = rest;
            }
            self.xml.push_str("</w:p>");
            for block in blocks {
                self.block(block, inside);
            }
        }
    }

    fn table(&mut self, aligns: &[Align], head: &[Rich], rows: &[Vec<Rich>], place: Place) {
        let columns = head.len().clamp(1, MAX_COLUMNS);
        let width = (TEXT_WIDTH - place.indent) / columns;
        let _ = write!(
            self.xml,
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/>\
             <w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblInd w:w=\"{}\" w:type=\"dxa\"/></w:tblPr>\
             <w:tblGrid>",
            width * columns,
            place.indent
        );
        for _ in 0..columns {
            let _ = write!(self.xml, "<w:gridCol w:w=\"{width}\"/>");
        }
        self.xml.push_str("</w:tblGrid>");
        self.row(aligns, head, columns, width, true);
        for row in rows {
            self.row(aligns, row, columns, width, false);
        }
        // Without something between them, two tables would become one.
        self.xml
            .push_str("</w:tbl><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>");
    }

    /// A row of exactly `columns` cells: Word refuses a file with too many, and the cells that
    /// have no column of their own share the last one.
    fn row(&mut self, aligns: &[Align], cells: &[Rich], columns: usize, width: usize, head: bool) {
        self.xml.push_str("<w:tr>");
        if head {
            self.xml.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        let bold: &[&Style] = if head { &[&Style::Bold] } else { &[] };
        for column in 0..columns {
            let _ = write!(
                self.xml,
                "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/></w:tcPr>"
            );
            let side = match aligns.get(column) {
                Some(Align::Right) => "<w:jc w:val=\"right\"/>",
                Some(Align::Center) => "<w:jc w:val=\"center\"/>",
                _ => "",
            };
            let end = if column + 1 == columns {
                cells.len()
            } else {
                column + 1
            };
            let own = cells.get(column..end).unwrap_or_default();
            // A cell without a paragraph is a damaged file.
            for cell in own.iter().map(Some).chain(own.is_empty().then_some(None)) {
                let _ = write!(
                    self.xml,
                    "<w:p><w:pPr><w:spacing w:after=\"0\"/>{side}</w:pPr>"
                );
                if let Some(cell) = cell {
                    self.rich(cell, bold);
                }
                self.xml.push_str("</w:p>");
            }
            self.xml.push_str("</w:tc>");
        }
        self.xml.push_str("</w:tr>");
    }

    fn pieces(&mut self, pieces: &[Piece]) {
        for (n, piece) in pieces.iter().enumerate() {
            if n > 0 {
                self.run("\n", &[]);
            }
            match piece {
                Piece::Text(text) => self.rich(text, &[]),
                Piece::Image(image) => {
                    let name = if image.alt.is_empty() {
                        &image.src
                    } else {
                        &image.alt
                    };
                    let mut text = Rich::plain(&(self.image)(name));
                    if let Some(link) = &image.link {
                        text.spans
                            .push((0..text.text.len(), Style::Link(link.clone())));
                    }
                    self.rich(&text, &[&Style::Italic]);
                }
            }
        }
    }

    /// `text` with its styles, and with `all` on top of them. A link that does not act has its
    /// address after it.
    fn rich(&mut self, text: &Rich, all: &[&Style]) {
        for (range, mut styles) in text.runs() {
            styles.extend(all);
            let link = styles.iter().find_map(|s| match s {
                Style::Link(address) => link_target(address),
                _ => None,
            });
            if let Some(target) = link {
                let id = self.link(target);
                let _ = write!(self.xml, "<w:hyperlink r:id=\"link{id}\">");
                self.run(&text.text[range.clone()], &styles);
                self.xml.push_str("</w:hyperlink>");
            } else {
                styles.retain(|s| !matches!(s, Style::Link(_)));
                self.run(&text.text[range.clone()], &styles);
            }
            for (linked, address) in text.links().filter(|(l, _)| l.end == range.end) {
                if link_target(address).is_none() && text.text.get(linked) != Some(address) {
                    self.run(&format!(" ({address})"), &[]);
                }
            }
        }
    }

    fn link(&mut self, target: String) -> usize {
        if let Some(id) = self.ids.get(&target) {
            return *id;
        }
        let id = self.links.len();
        self.links.push(target.clone());
        self.ids.insert(target, id);
        id
    }

    fn run(&mut self, text: &str, styles: &[&Style]) {
        if text.is_empty() {
            return;
        }
        let has = |style: &Style| styles.contains(&style);
        self.xml.push_str("<w:r><w:rPr>");
        // In the order of the schema. Of the two character styles the link's wins.
        if styles.iter().any(|s| matches!(s, Style::Link(_))) {
            self.xml.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
        } else if has(&Style::Code) {
            self.xml.push_str("<w:rStyle w:val=\"InlineCode\"/>");
        }
        for (style, tag) in [
            (Style::Bold, "<w:b/>"),
            (Style::Italic, "<w:i/>"),
            (Style::Strike, "<w:strike/>"),
        ] {
            if has(&style) {
                self.xml.push_str(tag);
            }
        }
        self.xml.push_str("</w:rPr>");
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.find(['\n', '\t']).unwrap_or(rest.len());
            if end > 0 {
                self.xml.push_str("<w:t xml:space=\"preserve\">");
                escape(&rest[..end], &mut self.xml);
                self.xml.push_str("</w:t>");
            }
            match rest.as_bytes().get(end) {
                Some(b'\n') => self.xml.push_str("<w:br/>"),
                Some(_) => self.xml.push_str("<w:tab/>"),
                None => break,
            }
            rest = &rest[end + 1..];
        }
        self.xml.push_str("</w:r>");
    }

    fn file(self) -> io::Result<Vec<u8>> {
        let document = format!(
            "{XML}<w:document {MAIN} xmlns:r=\"{RELATIONSHIPS}\"><w:body>{}<w:sectPr>\
             <w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
             w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
             </w:sectPr></w:body></w:document>",
            self.xml
        );
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            ("[Content_Types].xml", CONTENT_TYPES),
            ("_rels/.rels", ROOT_RELATIONSHIPS),
            ("word/document.xml", &document),
            ("word/_rels/document.xml.rels", &relationships(&self.links)),
            ("word/styles.xml", &styles()),
            ("word/numbering.xml", &numbering(&self.starts)),
            ("word/settings.xml", SETTINGS),
        ] {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(content.as_bytes())?;
        }
        Ok(zip.finish()?.into_inner())
    }
}

/// Appends `text` as XML text or an attribute's value, without the characters XML cannot hold.
fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
}

/// `address` as Word takes it, if it is one that may act: the web or a mail address. The others,
/// such as `file:` and scripts, could run something or send the user's Windows name to a server.
/// Word calls a file with a malformed address damaged, so what cannot be in one is encoded and a
/// host that is not plainly a name is refused.
fn link_target(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    let target = match scheme.as_str() {
        "mailto" => {
            let (name, host) = rest.split_once('@')?;
            let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
            (!name.is_empty() && name.chars().all(plain) && is_host(host))
                .then(|| format!("mailto:{rest}"))?
        }
        "http" | "https" => {
            let rest = rest.strip_prefix("//")?;
            let (place, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
            let host = match place.split_once(':') {
                Some((host, port)) => {
                    let digits = port.bytes().all(|b| b.is_ascii_digit());
                    port.parse::<u16>().ok().filter(|_| digits)?;
                    host
                }
                None => place,
            };
            is_host(host).then(|| format!("{scheme}://{place}{}", encoded(path)))?
        }
        _ => return None,
    };
    (target.len() <= MAX_LINK).then_some(target)
}

fn is_host(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// The rest of an address after its host, with what an address cannot hold percent-encoded.
fn encoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut fragment = false;
    for (at, byte) in bytes.iter().enumerate() {
        let kept = match byte {
            b'%' => bytes
                .get(at + 1..at + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
            b'#' => !std::mem::replace(&mut fragment, true),
            _ => byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?".contains(byte),
        };
        if kept {
            out.push(char::from(*byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const MAIN: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
</Types>";

const ROOT_RELATIONSHIPS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"document\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>";

/// Without the mode Word opens the file as one from an old version.
const SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:compat>\
<w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/>\
</w:compat></w:settings>";

fn relationships(links: &[String]) -> String {
    let mut xml = format!(
        "{XML}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
    );
    for part in ["styles", "numbering", "settings"] {
        let _ = write!(
            xml,
            "<Relationship Id=\"{part}\" Type=\"{RELATIONSHIPS}/{part}\" Target=\"{part}.xml\"/>"
        );
    }
    for (id, target) in links.iter().enumerate() {
        let _ = write!(
            xml,
            "<Relationship Id=\"link{id}\" Type=\"{RELATIONSHIPS}/hyperlink\" Target=\""
        );
        escape(target, &mut xml);
        xml.push_str("\" TargetMode=\"External\"/>");
    }
    xml.push_str("</Relationships>");
    xml
}

/// The bulleted list, and a numbered one for each of `starts`, so that each counts by itself.
fn numbering(starts: &[(usize, u64)]) -> String {
    let mut xml = format!("{XML}<w:numbering {MAIN}>");
    for (id, format) in ["bullet", "decimal"].into_iter().enumerate() {
        let _ = write!(
            xml,
            "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"
        );
        for level in 0..LEVELS {
            let mark = if format == "bullet" {
                "\u{2022}".to_owned()
            } else {
                format!("%{}.", level + 1)
            };
            let _ = write!(
                xml,
                "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/>\
                 <w:lvlText w:val=\"{mark}\"/><w:lvlJc w:val=\"left\"/><w:pPr>\
                 <w:ind w:left=\"{}\" w:hanging=\"{STEP}\"/></w:pPr></w:lvl>",
                STEP * (level + 1)
            );
        }
        xml.push_str("</w:abstractNum>");
    }
    let _ = write!(
        xml,
        "<w:num w:numId=\"{BULLETS}\"><w:abstractNumId w:val=\"0\"/></w:num>"
    );
    for (ix, (level, first)) in starts.iter().enumerate() {
        let _ = write!(
            xml,
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride \
             w:ilvl=\"{level}\"><w:startOverride w:val=\"{first}\"/></w:lvlOverride></w:num>",
            BULLETS + 1 + ix
        );
    }
    xml.push_str("</w:numbering>");
    xml
}

fn styles() -> String {
    let mut xml = format!(
        "{XML}<w:styles {MAIN}><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/>\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"120\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
         </w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/>\
         <w:qFormat/></w:style>\
         <w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\">\
         <w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar>\
         <w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/>\
         <w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar>\
         </w:tblPr></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/>\
         <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr>\
         <w:spacing w:after=\"240\"/></w:pPr><w:rPr><w:sz w:val=\"44\"/><w:szCs w:val=\"44\"/>\
         </w:rPr></w:style>"
    );
    for level in 1..=7_usize {
        let size = [32, 30, 28, 26, 24, 22, 22][level - 1];
        let _ = write!(
            xml,
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{level}\">\
             <w:name w:val=\"heading {level}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/>\
             <w:spacing w:before=\"240\" w:after=\"80\"/><w:outlineLvl w:val=\"{}\"/></w:pPr>\
             <w:rPr><w:b/><w:color w:val=\"{}\"/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>\
             </w:rPr></w:style>",
            level - 1,
            // Who is speaking stands apart from the headings of a reply.
            if level == 1 { "315FBD" } else { "1E1F22" }
        );
    }
    let code_font = "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>\
                     <w:noProof/>";
    let _ = write!(
        xml,
        "<w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/>\
         <w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr><w:pBdr><w:left w:val=\"single\" \
         w:sz=\"12\" w:space=\"8\" w:color=\"BFBFBF\"/></w:pBdr></w:pPr><w:rPr>\
         <w:color w:val=\"595959\"/></w:rPr></w:style>\
         <w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Code\">\
         <w:name w:val=\"Code\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr>\
         <w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F3F5\"/>\
         <w:spacing w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:rPr>{code_font}\
         <w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/></w:rPr></w:style>\
         <w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"InlineCode\">\
         <w:name w:val=\"Inline Code\"/><w:rPr>{code_font}<w:sz w:val=\"20\"/>\
         <w:szCs w:val=\"20\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F3F5\"/></w:rPr>\
         </w:style>\
         <w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/>\
         <w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr></w:style>\
         <w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/>\
         <w:basedOn w:val=\"TableNormal\"/><w:tblPr><w:tblBorders>"
    );
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        let _ = write!(
            xml,
            "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/>"
        );
    }
    xml.push_str("</w:tblBorders></w:tblPr></w:style></w:styles>");
    xml
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use roxmltree::{Document, Node};
    use zip::ZipArchive;

    use super::*;

    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    fn reply(text: &str) -> Vec<u8> {
        let sections = [Section {
            heading: "Model",
            notes: Vec::new(),
            text: Text::Markdown(text),
        }];
        write_docx("T", &sections, &|name| format!("[image: {name}]")).unwrap()
    }

    fn part(file: &[u8], name: &str) -> String {
        let mut zip = ZipArchive::new(Cursor::new(file)).unwrap();
        let mut xml = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
        xml
    }

    /// The elements called `name` of a part.
    fn all<'a>(xml: &'a Document<'a>, name: &str) -> Vec<Node<'a, 'a>> {
        let nodes = xml.descendants();
        nodes.filter(|n| n.has_tag_name((W, name))).collect()
    }

    fn values<'a>(xml: &'a Document<'a>, name: &str) -> Vec<&'a str> {
        let elements = all(xml, name).into_iter();
        elements.filter_map(|n| n.attribute((W, "val"))).collect()
    }

    fn said(node: Node<'_, '_>) -> String {
        let texts = node.descendants().filter(|n| n.has_tag_name((W, "t")));
        texts.filter_map(|n| n.text()).collect()
    }

    /// Every part is well-formed, every style, list and link used is there, and every row and
    /// cell has what Word asks of it.
    fn check(file: &[u8]) {
        let names: Vec<String> = ZipArchive::new(Cursor::new(file))
            .unwrap()
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        assert_eq!(names.len(), 7);
        for name in &names {
            let xml = part(file, name);
            Document::parse(&xml).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let (body, styles) = (
            part(file, "word/document.xml"),
            part(file, "word/styles.xml"),
        );
        let numbering = part(file, "word/numbering.xml");
        let rels = part(file, "word/_rels/document.xml.rels");
        let body = Document::parse(&body).unwrap();
        let styles = Document::parse(&styles).unwrap();
        let defined: Vec<_> = all(&styles, "style")
            .iter()
            .filter_map(|s| s.attribute((W, "styleId")))
            .collect();
        for used in ["pStyle", "rStyle", "tblStyle"] {
            for style in values(&body, used) {
                assert!(defined.contains(&style), "{style}");
            }
        }
        let numbering = Document::parse(&numbering).unwrap();
        let lists: Vec<_> = all(&numbering, "num")
            .iter()
            .filter_map(|n| n.attribute((W, "numId")))
            .collect();
        for list in values(&body, "numId") {
            assert!(lists.contains(&list), "{list}");
        }
        let rels = Document::parse(&rels).unwrap();
        let ids: Vec<_> = rels
            .descendants()
            .filter_map(|n| n.attribute("Id"))
            .collect();
        for link in all(&body, "hyperlink") {
            assert!(ids.contains(&link.attribute((RELATIONSHIPS, "id")).unwrap()));
        }
        for table in all(&body, "tbl") {
            let columns =
                |n: Node<'_, '_>, name| n.children().filter(|c| c.has_tag_name((W, name))).count();
            let grid = table.children().find(|c| c.has_tag_name((W, "tblGrid")));
            let expected = columns(grid.unwrap(), "gridCol");
            assert!((1..=MAX_COLUMNS).contains(&expected));
            for row in table.children().filter(|c| c.has_tag_name((W, "tr"))) {
                assert_eq!(columns(row, "tc"), expected);
            }
            assert!(all(&body, "tc").iter().all(|c| columns(*c, "p") > 0));
        }
    }

    #[test]
    fn what_a_reply_is_made_of_survives() {
        let file = reply(
            "# Plan\n\nSee **the _docs_** at [the site](https://example.com/a?b=c&d=e#f).\n\n\
             3. three\n4. four\n   - inner\n\n- [x] done\n- [ ] open\n\n> quoted\n\n\
             | Item | Price |\n|:--|--:|\n| Rent | 900 |\n\n```rust\nfn main() {\n\tok();\n}\n```\n\n\
             ---\n\n![a cat](cat.png)",
        );
        check(&file);
        let xml = part(&file, "word/document.xml");
        let body = Document::parse(&xml).unwrap();
        let paragraph = |text: &str| {
            let mut all = all(&body, "p").into_iter();
            all.rfind(|p| said(*p) == text).unwrap()
        };
        let has = |node: Node<'_, '_>, name: &str, value: &str| {
            node.descendants()
                .any(|n| n.has_tag_name((W, name)) && n.attribute((W, "val")) == Some(value))
        };
        let has_child =
            |node: Node<'_, '_>, name: &str| node.descendants().any(|n| n.has_tag_name((W, name)));
        assert!(has(paragraph("T"), "pStyle", "Title"));
        assert!(has(paragraph("Model"), "pStyle", "Heading1"));
        assert!(has(paragraph("Plan"), "pStyle", "Heading2"));
        assert!(has(paragraph("quoted"), "pStyle", "Quote"));
        assert!(has(paragraph("900"), "jc", "right"));
        let code = paragraph("fn main() {ok();}");
        assert!(has(code, "pStyle", "Code"));
        assert_eq!(all(&body, "br").len(), 2);
        assert_eq!(
            code.descendants()
                .filter(|n| n.has_tag_name((W, "tab")))
                .count(),
            1
        );
        // The numbers go on from three, and the list inside is one level down.
        assert!(has(paragraph("three"), "numId", "2") && has(paragraph("four"), "numId", "2"));
        assert!(has(paragraph("inner"), "numId", "1") && has(paragraph("inner"), "ilvl", "1"));
        let numbering = part(&file, "word/numbering.xml");
        assert_eq!(
            values(&Document::parse(&numbering).unwrap(), "startOverride"),
            ["3"]
        );
        assert!(has_child(paragraph("\u{2611}done"), "tabs"));
        paragraph("[image: a cat]");
        let link = all(&body, "hyperlink")[0];
        assert_eq!(said(link), "the site");
        let rels = part(&file, "word/_rels/document.xml.rels");
        assert!(rels.contains("Target=\"https://example.com/a?b=c&amp;d=e#f\""));
        let docs = all(&body, "r").into_iter().find(|r| said(*r) == "docs");
        let marks: Vec<_> = docs
            .unwrap()
            .descendants()
            .map(|n| n.tag_name().name())
            .collect();
        assert!(marks.contains(&"b") && marks.contains(&"i"));
    }

    #[test]
    fn the_app_reads_back_what_it_writes() {
        let sections = [
            Section {
                heading: "You",
                notes: vec!["(1 image, not included)".into()],
                text: Text::Plain("**as** typed\nsecond line\n\n\n  <b> & \"so\""),
            },
            Section {
                heading: "Model",
                notes: Vec::new(),
                text: Text::Markdown("- Раз\n- два"),
            },
        ];
        let file = write_docx("Чат", &sections, &|name| name.to_owned()).unwrap();
        check(&file);
        assert_eq!(
            crate::docx::read(&file).unwrap(),
            "Чат\nYou\n(1 image, not included)\n**as** typed\nsecond line\n  <b> & \"so\"\n\
             Model\n- Раз\n- два"
        );
    }

    #[test]
    fn hostile_text_stays_text() {
        let evil = "</w:t></w:r></w:p><w:p>&bogus; <!-- ]]> \u{0}\u{1}\u{b}\u{1b}\u{fffe}\u{ffff} \
                    <?xml?> \u{202e}x\u{1f469}\u{200d}\u{1f4bb}";
        let sections = [Section {
            heading: evil,
            notes: vec![evil.into()],
            text: Text::Plain(evil),
        }];
        let file = write_docx(evil, &sections, &|name| name.to_owned()).unwrap();
        check(&file);
        assert!(
            crate::docx::read(&file)
                .unwrap()
                .contains("</w:t></w:r></w:p><w:p>&bogus;")
        );
        let markdown = format!(
            "# {evil}\n\n`{evil}`\n\n```\n{evil}\n```\n\n| {evil} |\n|---|\n| {evil} |\n\n\
             ![{evil}](\"><x>)\n\n[{evil}](https://example.com/\"><evil/>&amp;\u{1})"
        );
        check(&reply(&markdown));
        for odd in [
            "",
            "|",
            "- ",
            "1. ",
            "> ",
            "```",
            "|a|\n|-|",
            "- ```\n  x",
            "- - - x",
            "- > 1. x",
        ] {
            check(&reply(odd));
        }
    }

    #[test]
    fn deep_wide_and_endless_things_keep_to_words_limits() {
        check(&reply(&format!("{}x", "> ".repeat(500))));
        let mut nested = String::new();
        for depth in 0..40 {
            nested.push_str(&format!("{}1. x\n", "   ".repeat(depth)));
        }
        let file = reply(&nested);
        check(&file);
        let xml = part(&file, "word/document.xml");
        let levels = Document::parse(&xml).unwrap();
        assert!(
            values(&levels, "ilvl")
                .iter()
                .all(|l| l.parse::<usize>().unwrap() < LEVELS)
        );
        let wide = |cell: &str| format!("|{}\n", format!("{cell}|").repeat(100));
        let file = reply(&format!("{}{}{}", wide("h"), wide("-"), wide("c")));
        check(&file);
        // None of the cells is lost.
        assert_eq!(
            said(
                Document::parse(&part(&file, "word/document.xml"))
                    .unwrap()
                    .root()
            )
            .matches('c')
            .count(),
            100
        );
        check(&reply("999999999. x"));
    }

    #[test]
    fn only_links_to_the_web_and_mail_act() {
        for (address, target) in [
            ("https://example.com", "https://example.com"),
            (
                "HTTP://Example.com:8080/a b",
                "http://Example.com:8080/a%20b",
            ),
            (
                "https://e.com/мир?q=\"<>\"#a#b",
                "https://e.com/%D0%BC%D0%B8%D1%80?q=%22%3C%3E%22#a%23b",
            ),
            ("https://e.com/100%/%41", "https://e.com/100%25/%41"),
            ("mailto:a.b+c@example.com", "mailto:a.b+c@example.com"),
        ] {
            assert_eq!(link_target(address).as_deref(), Some(target), "{address}");
        }
        let long = format!("https://e.com/{}", "a".repeat(MAX_LINK));
        for address in [
            "file:///C:/Windows/notepad.exe",
            "\\\\server\\share\\x",
            "file://server/share",
            "javascript:alert(1)",
            "ms-word:ofe|u|https://e.com/x.docx",
            "https:example.com",
            "https://",
            "https://user@e.com",
            "https://[::1/",
            "https://e..com/",
            "https://e.com:99999/",
            "https://e.com:+80/",
            "https://-e.com/",
            "https://пример.рф/",
            "mailto:a@b@c",
            "mailto:a@b.com?attach=C:\\x",
            "page.html",
            "#part",
            "",
            &long,
        ] {
            assert_eq!(link_target(address), None, "{address}");
        }
    }

    #[test]
    fn a_link_that_does_not_act_keeps_its_address() {
        let file = reply("Run [the **file**](file:///C:/x.exe) now, <ftp://e.com/x>");
        check(&file);
        assert!(!part(&file, "word/_rels/document.xml.rels").contains("External"));
        assert!(
            crate::docx::read(&file)
                .unwrap()
                .ends_with("Run the file (file:///C:/x.exe) now, ftp://e.com/x")
        );
    }

    #[test]
    fn a_link_used_twice_is_written_once() {
        let file = reply("[a](https://e.com/) [b](https://e.com/) [c](https://e.com/c)");
        check(&file);
        let rels = part(&file, "word/_rels/document.xml.rels");
        assert_eq!(rels.matches("External").count(), 2);
    }
}
