//! Markdown: cores para a edição (linha a linha) e conversão para RTF, que é o que a
//! visão formatada mostra.

use crate::images::{self, Reference};
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Extensões tratadas como Markdown.
pub fn is_markdown(path: &std::path::Path) -> bool {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    matches!(extension.as_deref(), Some("md" | "markdown" | "mdown" | "mkd" | "mkdn"))
}

/// Desfaz o `%20` e afins de um endereço de link.
pub fn decode_url(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------- Cores na edição ----------

/// Estilo de cada trecho no editor. O número é o estilo do Scintilla; 0 é o texto comum.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Text = 0,
    Heading = 1,
    Emphasis = 2,
    Strong = 3,
    Code = 4,
    LinkText = 5,
    Url = 6,
    Quote = 7,
    ListMarker = 8,
    /// Sinais da sintaxe: `#`, `**`, `>`, colchetes...
    Markup = 9,
    Strike = 10,
    /// Linhas de um bloco de código e as cercas ``` que o delimitam.
    Fence = 11,
    /// Selo de imagem (`![título](caminho)`, ver `images`): o `!`, que aparece como um ícone.
    ImageIcon = 12,
    /// O `[` e o `](caminho)` do selo, que não aparecem.
    ImageHidden = 13,
    ImageTitle = 14,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Text, Kind::Heading, Kind::Emphasis, Kind::Strong, Kind::Code, Kind::LinkText,
        Kind::Url, Kind::Quote, Kind::ListMarker, Kind::Markup, Kind::Strike, Kind::Fence,
        Kind::ImageIcon, Kind::ImageHidden, Kind::ImageTitle,
    ];

    pub fn is_image(self) -> bool {
        matches!(self, Kind::ImageIcon | Kind::ImageHidden | Kind::ImageTitle)
    }
}

/// Pinta os selos de imagem de uma referência.
fn paint_image(reference: &Reference, styles: &mut [u8]) {
    styles[reference.start] = Kind::ImageIcon as u8;
    styles[reference.start + 1..reference.end].fill(Kind::ImageHidden as u8);
    styles[reference.title.clone()].fill(Kind::ImageTitle as u8);
}

/// Linha de um arquivo que não é Markdown: só os selos de imagem.
pub fn style_plain(line: &[u8], styles: &mut [u8]) {
    styles.fill(Kind::Text as u8);
    for reference in images::all(line) {
        paint_image(&reference, styles);
    }
}

/// Estado no fim de uma linha. 0: fora de bloco de código. Dentro, o bit 1 vale 1,
/// o bit 2 diz se a cerca é de `~` e o resto guarda quantos caracteres ela tem.
pub type LineState = i32;

/// Cerca de bloco de código: caractere e tamanho.
fn fence(line: &[u8]) -> Option<(u8, usize, usize)> {
    let indent = line.iter().take_while(|&&b| b == b' ').count();
    let rest = &line[indent..];
    let mark = *rest.first()?;
    if indent > 3 || (mark != b'`' && mark != b'~') {
        return None;
    }
    let count = rest.iter().take_while(|&&b| b == mark).count();
    if count < 3 || (mark == b'`' && rest[count..].contains(&b'`')) {
        return None;
    }
    Some((mark, count, indent))
}

/// Pinta uma linha (com ou sem a quebra no fim) e devolve o estado para a próxima.
/// `styles` tem o mesmo tamanho de `line`.
pub fn style_line(line: &[u8], state: LineState, styles: &mut [u8]) -> LineState {
    styles.fill(Kind::Text as u8);
    let end = line.len() - line.iter().rev().take_while(|&&b| b == b'\n' || b == b'\r').count();
    let text = &line[..end];
    let paint = |styles: &mut [u8], range: std::ops::Range<usize>, kind: Kind| styles[range].fill(kind as u8);

    if state & 1 != 0 {
        let (mark, count) = (if state & 2 != 0 { b'~' } else { b'`' }, (state >> 2) as usize);
        paint(styles, 0..line.len(), Kind::Fence);
        let closes = fence(text).is_some_and(|(m, n, indent)| {
            m == mark && n >= count && text[indent + n..].iter().all(u8::is_ascii_whitespace)
        });
        return if closes { 0 } else { state };
    }
    if let Some((mark, count, _)) = fence(text) {
        paint(styles, 0..line.len(), Kind::Fence);
        return 1 | ((mark == b'~') as i32) << 1 | (count.min(1 << 20) as i32) << 2;
    }

    let indent = text.iter().take_while(|&&b| b == b' ').count();
    if indent > 3 {
        inline(text, indent, end, Kind::Text, styles);
        return 0;
    }
    let mut i = indent;
    let hashes = text[i..].iter().take_while(|&&b| b == b'#').count();
    if (1..=6).contains(&hashes) && text.get(i + hashes).is_none_or(|&b| b == b' ' || b == b'\t') {
        paint(styles, i..i + hashes, Kind::Markup);
        inline(text, i + hashes, end, Kind::Heading, styles);
        return 0;
    }
    if is_rule(&text[i..]) || is_setext(&text[i..]) {
        paint(styles, i..end, Kind::Markup);
        return 0;
    }
    let mut base = Kind::Text;
    while text.get(i) == Some(&b'>') {
        styles[i] = Kind::Markup as u8;
        i += 1;
        if text.get(i) == Some(&b' ') {
            i += 1;
        }
        base = Kind::Quote;
        i += text[i..].iter().take_while(|&&b| b == b' ').count().min(3);
    }
    if let Some(len) = list_marker(&text[i..]) {
        paint(styles, i..i + len, Kind::ListMarker);
        i += len;
        let task = &text[i..];
        if task.len() >= 3 && task[0] == b'[' && b" xX".contains(&task[1]) && task[2] == b']' {
            paint(styles, i..i + 3, Kind::ListMarker);
            i += 3;
        }
    }
    inline(text, i, end, base, styles);
    0
}

/// `---`, `***` ou `___`, com espaços no meio.
fn is_rule(text: &[u8]) -> bool {
    let marks: Vec<u8> = text.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    marks.len() >= 3 && b"-*_".iter().any(|&m| marks.iter().all(|&b| b == m))
}

/// Linha de `===` que transforma a de cima em título.
fn is_setext(text: &[u8]) -> bool {
    let trimmed = text.trim_ascii_end();
    !trimmed.is_empty() && trimmed.iter().all(|&b| b == b'=')
}

/// Tamanho do marcador de lista (`- `, `* `, `+ `, `1. `, `2) `), espaço incluído.
fn list_marker(text: &[u8]) -> Option<usize> {
    let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
    let len = match text.first()? {
        b'-' | b'*' | b'+' => 1,
        _ if (1..=9).contains(&digits) && matches!(text.get(digits), Some(b'.' | b')')) => digits + 1,
        _ => return None,
    };
    match text.get(len) {
        None => Some(len),
        Some(b' ' | b'\t') => Some(len + 1),
        _ => None,
    }
}

/// Quantas vezes `mark` se repete a partir de `i`.
fn run(text: &[u8], i: usize, end: usize, mark: u8) -> usize {
    text[i..end].iter().take_while(|&&b| b == mark).count()
}

/// Ênfase, código, links e URLs dentro de `text[start..end]`.
fn inline(text: &[u8], start: usize, end: usize, base: Kind, styles: &mut [u8]) {
    styles[start..end].fill(base as u8);
    let mut i = start;
    while i < end {
        let c = text[i];
        let next = match c {
            b'\\' if i + 1 < end && text[i + 1].is_ascii_punctuation() => {
                styles[i] = Kind::Markup as u8;
                i + 2
            }
            b'`' => code_span(text, i, end, styles),
            b'*' | b'_' | b'~' => emphasis(text, i, end, styles),
            b'!' if text.get(i + 1) == Some(&b'[') && i + 1 < end => match images::parse(text, i, end) {
                Some(reference) => {
                    paint_image(&reference, styles);
                    reference.end
                }
                None => image_link(text, i, end, styles),
            },
            b'[' => link(text, i, end, styles).unwrap_or(i + 1),
            b'<' => autolink(text, i, end, styles).unwrap_or(i + 1),
            b'h' if (i == 0 || !text[i - 1].is_ascii_alphanumeric())
                && (text[i..end].starts_with(b"http://") || text[i..end].starts_with(b"https://")) =>
            {
                let mut stop = i + text[i..end].iter().take_while(|b| !b.is_ascii_whitespace() && **b != b'<').count();
                while stop > i && b".,;:!?)'\"".contains(&text[stop - 1]) {
                    stop -= 1;
                }
                styles[i..stop].fill(Kind::Url as u8);
                stop
            }
            _ => i + 1,
        };
        i = next.max(i + 1);
    }
}

/// Imagem da web, `![texto](https://...)`: pintada como link.
fn image_link(text: &[u8], i: usize, end: usize, styles: &mut [u8]) -> usize {
    match link(text, i + 1, end, styles) {
        Some(next) => {
            styles[i] = Kind::Markup as u8;
            next
        }
        None => i + 1,
    }
}

fn code_span(text: &[u8], i: usize, end: usize, styles: &mut [u8]) -> usize {
    let n = run(text, i, end, b'`');
    let mut j = i + n;
    while j < end {
        if text[j] == b'`' {
            let m = run(text, j, end, b'`');
            if m == n {
                styles[i..i + n].fill(Kind::Markup as u8);
                styles[i + n..j].fill(Kind::Code as u8);
                styles[j..j + n].fill(Kind::Markup as u8);
                return j + n;
            }
            j += m;
        } else {
            j += 1;
        }
    }
    i + n
}

fn emphasis(text: &[u8], i: usize, end: usize, styles: &mut [u8]) -> usize {
    let mark = text[i];
    let total = run(text, i, end, mark);
    let (n, kind) = match (mark, total) {
        (b'~', 2) => (2, Kind::Strike),
        (b'~', _) => return i + total,
        (_, 1) => (1, Kind::Emphasis),
        _ => (2, Kind::Strong),
    };
    let word = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
    // Quem abre precisa de algo logo depois; `_` no meio de palavra não conta.
    if i + n >= end || text[i + n].is_ascii_whitespace() || (mark == b'_' && i > 0 && word(text.get(i - 1))) {
        return i + total;
    }
    let mut j = i + n + 1;
    while j + n <= end {
        let fits = text[j..j + n].iter().all(|&b| b == mark)
            && !text[j - 1].is_ascii_whitespace()
            && text[j - 1] != mark
            && (j + n == end || text[j + n] != mark)
            && !(mark == b'_' && j + n < end && word(text.get(j + n)));
        if fits {
            styles[i..i + n].fill(Kind::Markup as u8);
            inline(text, i + n, j, kind, styles);
            styles[j..j + n].fill(Kind::Markup as u8);
            return j + n;
        }
        j += 1;
    }
    i + total
}

/// `[texto](url)` e `[texto][referência]`, com `i` no `[`.
fn link(text: &[u8], i: usize, end: usize, styles: &mut [u8]) -> Option<usize> {
    let close = matching(text, i, end, b'[', b']')?;
    let (open, shut) = match text.get(close + 1) {
        Some(b'(') if close + 1 < end => (b'(', b')'),
        Some(b'[') if close + 1 < end => (b'[', b']'),
        _ => return None,
    };
    let target_end = matching(text, close + 1, end, open, shut)?;
    styles[i] = Kind::Markup as u8;
    inline(text, i + 1, close, Kind::LinkText, styles);
    styles[close..close + 2].fill(Kind::Markup as u8);
    styles[close + 2..target_end].fill(Kind::Url as u8);
    styles[target_end] = Kind::Markup as u8;
    Some(target_end + 1)
}

/// Posição do `shut` que fecha o `open` em `i`.
fn matching(text: &[u8], i: usize, end: usize, open: u8, shut: u8) -> Option<usize> {
    let mut depth = 0;
    let mut j = i;
    while j < end {
        match text[j] {
            b'\\' => j += 1,
            b if b == open => depth += 1,
            b if b == shut => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// `<https://...>` ou `<nome@site>`.
fn autolink(text: &[u8], i: usize, end: usize, styles: &mut [u8]) -> Option<usize> {
    let len = text[i + 1..end].iter().position(|&b| b == b'>')?;
    let inside = &text[i + 1..i + 1 + len];
    if inside.is_empty() || inside.iter().any(u8::is_ascii_whitespace) || !inside.iter().any(|&b| b == b':' || b == b'@') {
        return None;
    }
    styles[i] = Kind::Markup as u8;
    styles[i + 1..i + 1 + len].fill(Kind::Url as u8);
    styles[i + 1 + len] = Kind::Markup as u8;
    Some(i + 2 + len)
}

// ---------- Visão formatada (RTF) ----------

/// Cores da visão formatada, em COLORREF (0x00BBGGRR).
pub struct Palette {
    pub text: u32,
    pub dim: u32,
    pub link: u32,
    pub code_back: u32,
    pub border: u32,
    pub background: u32,
}

/// Índices na tabela de cores do RTF.
const TEXT: u8 = 1;
const DIM: u8 = 2;
const LINK: u8 = 3;
const CODE_BACK: u8 = 4;
const BORDER: u8 = 5;
const BACK: u8 = 6;

/// Tamanho do texto, em meios pontos.
const BODY: u32 = 22;
const CODE: u32 = 19;
/// Recuo de cada nível de lista ou citação, em twips.
const STEP: i32 = 400;

/// Converte para RTF. `width` é a largura útil em twips, usada em tabelas e blocos de código.
pub fn to_rtf(markdown: &str, palette: &Palette, width: i32) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut writer = Writer { width: width.max(2000), ..Writer::default() };
    writer.out.push_str("{\\rtf1\\ansi\\deff0\\uc1");
    writer.out.push_str("{\\fonttbl{\\f0\\fswiss Segoe UI;}{\\f1\\fmodern Consolas;}{\\f2\\fnil Segoe UI Symbol;}}");
    writer.out.push_str("{\\colortbl;");
    for color in [palette.text, palette.dim, palette.link, palette.code_back, palette.border, palette.background] {
        let (r, g, b) = (color & 0xFF, color >> 8 & 0xFF, color >> 16 & 0xFF);
        writer.out.push_str(&format!("\\red{r}\\green{g}\\blue{b};"));
    }
    writer.out.push_str("}\n");
    for event in Parser::new_ext(markdown, options) {
        writer.event(event);
    }
    writer.end_paragraph();
    writer.out.push('}');
    writer.out
}

#[derive(Default)]
struct Writer {
    out: String,
    width: i32,
    /// Listas abertas: o próximo número, ou `None` nas de marcador.
    lists: Vec<Option<u64>>,
    quotes: i32,
    /// Onde fica a barra de cada citação aberta, em twips.
    bars: Vec<i32>,
    /// Já escrevemos o `\pard` do parágrafo atual.
    open: bool,
    /// O parágrafo atual é uma linha de tabela (os de citação, para ter a barra).
    open_row: bool,
    /// Marcador do próximo parágrafo, que é o primeiro de um item de lista.
    marker: Option<String>,
    heading: Option<HeadingLevel>,
    /// Texto do bloco de código (ou de HTML) em andamento.
    code: Option<String>,
    table: Vec<Alignment>,
    table_head: bool,
    cells: Vec<String>,
    cell_start: usize,
}

impl Writer {
    fn indent(&self) -> i32 {
        (self.lists.len() as i32 + self.quotes) * STEP
    }

    fn text(&mut self, text: &str) {
        escape(&mut self.out, text);
    }

    fn start_paragraph(&mut self) {
        if self.open {
            return;
        }
        self.open = true;
        let indent = self.indent();
        let after = if self.lists.is_empty() { 160 } else { 40 };
        // O RichEdit não desenha borda de parágrafo: a barra da citação é a borda de uma célula.
        let left = match self.bars.last() {
            Some(&bar) => {
                let borders = cell_borders(&[("l", BORDER, 40)]);
                self.out.push_str(&format!("\\trowd\\trgaph0\\trleft{bar}{borders}\\cellx{}\\pard\\intbl", self.width));
                self.open_row = true;
                bar
            }
            None => {
                self.out.push_str("\\pard");
                0
            }
        };
        self.out.push_str(&format!("\\li{}\\sa{after}\\sl288\\slmult1", indent - left));
        if self.marker.is_some() {
            self.out.push_str(&format!("\\fi-{STEP}\\tx{}", indent - left));
        }
        self.out.push_str(&format!("\\plain\\f0\\fs{BODY}\\cf{TEXT}"));
        if self.quotes > 0 {
            self.out.push_str(&format!("\\cf{DIM}"));
        }
        if let Some(level) = self.heading {
            let (size, color) = match level {
                HeadingLevel::H1 => (40, TEXT),
                HeadingLevel::H2 => (32, TEXT),
                HeadingLevel::H3 => (27, TEXT),
                HeadingLevel::H4 => (24, TEXT),
                HeadingLevel::H5 => (BODY, TEXT),
                HeadingLevel::H6 => (BODY, DIM),
            };
            self.out.push_str(&format!("\\sb280\\sa120\\b\\fs{size}\\cf{color}"));
        }
        self.out.push(' ');
        if let Some(marker) = self.marker.take() {
            let symbol = marker.chars().all(|c| !c.is_ascii());
            self.out.push_str(if symbol { "{\\f2 " } else { "{" });
            escape(&mut self.out, &marker);
            self.out.push_str("}\\tab ");
        }
    }

    fn end_paragraph(&mut self) {
        if self.open {
            self.open = false;
            let end = if std::mem::take(&mut self.open_row) { "\\cell\\row\n" } else { "\\par\n" };
            self.out.push_str(end);
        }
    }

    /// Começa uma tabela de uma linha que ocupa a largura toda: blocos de código e linhas horizontais.
    fn block_row(&mut self, cell: &str) {
        let left = self.indent();
        self.out.push_str(&format!("\\trowd\\trgaph140\\trleft{left}{cell}\\cellx{}", self.width.max(left + 1000)));
    }

    fn event(&mut self, event: Event) {
        if let Some(code) = &mut self.code {
            match event {
                Event::Text(text) | Event::Html(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => self.code_block(),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                self.start_paragraph();
                self.text(&text);
            }
            Event::Code(text) => {
                self.start_paragraph();
                self.out.push_str(&format!("{{\\f1\\fs{CODE}\\highlight{CODE_BACK} "));
                self.text(&text);
                self.out.push('}');
            }
            Event::InlineHtml(text) | Event::Html(text) => {
                self.start_paragraph();
                // As poucas tags que a barra de formatação escreve. Liga e desliga, sem chaves,
                // para uma tag sem par não desmontar o RTF.
                let tag = text.trim().to_ascii_lowercase();
                let control = match tag.as_str() {
                    "<u>" | "<ins>" => "\\ul ",
                    "</u>" | "</ins>" => "\\ulnone ",
                    "<br>" | "<br/>" | "<br />" => "\\line ",
                    _ => "",
                };
                if !control.is_empty() {
                    self.out.push_str(control);
                    return;
                }
                self.out.push_str(&format!("{{\\cf{DIM} "));
                self.text(&text);
                self.out.push('}');
            }
            Event::SoftBreak => {
                self.start_paragraph();
                self.out.push(' ');
            }
            Event::HardBreak => {
                self.start_paragraph();
                self.out.push_str("\\line ");
            }
            Event::Rule => {
                self.end_paragraph();
                self.block_row(&cell_borders(&[("b", BORDER, 20)]));
                self.out.push_str("\\pard\\intbl\\plain\\fs8\\cell\\row\n");
                self.spacer();
            }
            Event::TaskListMarker(done) => {
                let mark = if done { "\u{2611}" } else { "\u{2610}" };
                if self.marker.is_some() {
                    self.marker = Some(mark.into());
                } else {
                    self.start_paragraph();
                    self.out.push_str(&format!("{{\\f2 {}}} ", unicode(mark)));
                }
            }
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.end_paragraph();
                self.heading = Some(level);
            }
            Tag::BlockQuote(_) => {
                self.end_paragraph();
                self.bars.push(self.indent());
                self.quotes += 1;
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock => {
                self.end_paragraph();
                self.code = Some(String::new());
            }
            Tag::List(first) => {
                self.end_paragraph();
                self.lists.push(first);
            }
            Tag::Item => {
                self.end_paragraph();
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => ["\u{2022}", "\u{25E6}", "\u{25AA}"][(self.lists.len() + 2) % 3].to_owned(),
                };
                self.marker = Some(marker);
            }
            Tag::Table(alignments) => {
                self.end_paragraph();
                self.table = alignments;
            }
            Tag::TableHead => {
                self.table_head = true;
                self.cells.clear();
            }
            Tag::TableRow => self.cells.clear(),
            Tag::TableCell => {
                self.open = true;
                self.cell_start = self.out.len();
            }
            Tag::Emphasis => self.group("\\i"),
            Tag::Strong => self.group("\\b"),
            Tag::Strikethrough => self.group("\\strike"),
            Tag::Link { dest_url, .. } => self.link(&dest_url, ""),
            Tag::Image { dest_url, .. } => self.link(&dest_url, "["),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.end_paragraph(),
            TagEnd::Heading(_) => {
                self.end_paragraph();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.end_paragraph();
                self.bars.pop();
                self.quotes -= 1;
            }
            TagEnd::List(_) => {
                self.end_paragraph();
                self.lists.pop();
            }
            TagEnd::Item => {
                // Item vazio: o marcador ainda aparece.
                if self.marker.is_some() {
                    self.start_paragraph();
                }
                self.end_paragraph();
            }
            TagEnd::TableCell => {
                let cell = self.out.split_off(self.cell_start);
                self.cells.push(cell);
                self.open = false;
            }
            TagEnd::TableHead | TagEnd::TableRow => self.table_row(),
            TagEnd::Table => {
                self.table.clear();
                self.table_head = false;
                self.spacer();
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => self.out.push('}'),
            TagEnd::Link => self.out.push_str("}}}"),
            TagEnd::Image => self.out.push_str("]}}}"),
            _ => {}
        }
    }

    fn group(&mut self, control: &str) {
        self.start_paragraph();
        self.out.push('{');
        self.out.push_str(control);
        self.out.push(' ');
    }

    /// Link clicável. `prefix` vai antes do texto (imagens aparecem como `[descrição]`).
    fn link(&mut self, url: &str, prefix: &str) {
        self.start_paragraph();
        let url: String = url.chars().map(|c| if c == '"' { '\'' } else { c }).collect();
        self.out.push_str("{\\field{\\*\\fldinst{HYPERLINK \"");
        self.text(&url);
        self.out.push_str(&format!("\"}}}}{{\\fldrslt{{\\ul\\cf{LINK} {prefix}"));
    }

    fn table_row(&mut self) {
        let columns = self.table.len().max(1) as i32;
        let left = self.indent();
        let width = ((self.width - left) / columns).max(800);
        let border = format!("\\brdrs\\brdrw10\\brdrcf{BORDER}");
        self.out.push_str(&format!("\\trowd\\trgaph100\\trleft{left}"));
        for column in 1..=columns {
            for side in ["t", "l", "b", "r"] {
                self.out.push_str(&format!("\\clbrdr{side}{border}"));
            }
            if self.table_head {
                self.out.push_str(&format!("\\clcbpat{CODE_BACK}"));
            }
            self.out.push_str(&format!("\\cellx{}", left + column * width));
        }
        let cells = std::mem::take(&mut self.cells);
        for (i, cell) in cells.iter().enumerate().take(columns as usize) {
            let align = match self.table.get(i) {
                Some(Alignment::Center) => "\\qc",
                Some(Alignment::Right) => "\\qr",
                _ => "\\ql",
            };
            let bold = if self.table_head { "\\b" } else { "" };
            self.out.push_str(&format!("\\pard\\intbl{align}\\sa40\\plain\\f0\\fs{BODY}\\cf{TEXT}{bold} {cell}\\cell"));
        }
        for _ in cells.len()..columns as usize {
            self.out.push_str("\\pard\\intbl\\cell");
        }
        self.out.push_str("\\row\n");
        self.table_head = false;
    }

    fn code_block(&mut self) {
        let code = self.code.take().unwrap_or_default();
        let code = code.strip_suffix('\n').unwrap_or(&code);
        let borders = cell_borders(&[("t", CODE_BACK, 10), ("l", CODE_BACK, 10), ("b", CODE_BACK, 10), ("r", CODE_BACK, 10)]);
        self.block_row(&format!("{borders}\\clcbpat{CODE_BACK}"));
        self.out.push_str(&format!("\\pard\\intbl\\sb100\\sa100\\plain\\f1\\fs{CODE}\\cf{TEXT} "));
        for (i, line) in code.split('\n').enumerate() {
            if i > 0 {
                self.out.push_str("\\line ");
            }
            self.text(line.strip_suffix('\r').unwrap_or(line));
        }
        self.out.push_str("\\cell\\row\n");
        self.spacer();
    }

    /// Espaço depois de tabelas, que não têm espaçamento próprio.
    fn spacer(&mut self) {
        self.out.push_str(&format!("\\pard\\li{}\\plain\\fs12\\par\n", self.indent()));
    }
}

/// Bordas de uma célula: `(lado, cor, espessura)`. Os lados que faltam ficam da cor do fundo;
/// sem borda nenhuma, o RichEdit desenharia uma grade clara.
fn cell_borders(visible: &[(&str, u8, u32)]) -> String {
    let side = |side: &str| {
        let (color, width) = visible.iter().find(|v| v.0 == side).map_or((BACK, 10), |v| (v.1, v.2));
        format!("\\clbrdr{side}\\brdrs\\brdrw{width}\\brdrcf{color}")
    };
    ["t", "l", "b", "r"].into_iter().map(side).collect()
}

fn unicode(text: &str) -> String {
    let mut out = String::new();
    escape(&mut out, text);
    out
}

/// Escreve texto no RTF: só ASCII, o resto como `\uN?`.
fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\tab "),
            '\n' => out.push(' '),
            '\r' => {}
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{}?", *unit as i16));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada trecho como (texto, estilo), juntando bytes vizinhos de mesmo estilo.
    fn spans(line: &str, state: LineState) -> (Vec<(String, Kind)>, LineState) {
        let mut styles = vec![0; line.len()];
        let state = style_line(line.as_bytes(), state, &mut styles);
        let mut spans: Vec<(String, Kind)> = Vec::new();
        for (byte, style) in line.bytes().zip(styles) {
            let kind = Kind::ALL[style as usize];
            match spans.last_mut() {
                Some((text, last)) if *last == kind => text.push(byte as char),
                _ => spans.push(((byte as char).to_string(), kind)),
            }
        }
        (spans, state)
    }

    fn kinds(line: &str) -> Vec<(String, Kind)> {
        spans(line, 0).0
    }

    fn span(text: &str, kind: Kind) -> (String, Kind) {
        (text.to_owned(), kind)
    }

    #[test]
    fn headings_lists_and_quotes() {
        assert_eq!(
            kinds("## Titulo\r\n"),
            [span("##", Kind::Markup), span(" Titulo", Kind::Heading), span("\r\n", Kind::Text)]
        );
        assert_eq!(kinds("#hashtag"), [span("#hashtag", Kind::Text)]);
        assert_eq!(
            kinds("- [x] feito"),
            [span("- [x]", Kind::ListMarker), span(" feito", Kind::Text)]
        );
        assert_eq!(kinds("12. item")[0], span("12. ", Kind::ListMarker));
        assert_eq!(kinds("> nota"), [span(">", Kind::Markup), span(" ", Kind::Text), span("nota", Kind::Quote)]);
        assert_eq!(kinds("---"), [span("---", Kind::Markup)]);
        assert_eq!(kinds("-1 grau"), [span("-1 grau", Kind::Text)]);
    }

    #[test]
    fn inline_styles() {
        assert_eq!(
            kinds("a **forte** e *leve*"),
            [
                span("a ", Kind::Text),
                span("**", Kind::Markup),
                span("forte", Kind::Strong),
                span("**", Kind::Markup),
                span(" e ", Kind::Text),
                span("*", Kind::Markup),
                span("leve", Kind::Emphasis),
                span("*", Kind::Markup),
            ]
        );
        assert_eq!(kinds("snake_case_name"), [span("snake_case_name", Kind::Text)]);
        assert_eq!(kinds("2 * 3 * 4"), [span("2 * 3 * 4", Kind::Text)]);
        assert_eq!(
            kinds("use `x*y*z`"),
            [span("use ", Kind::Text), span("`", Kind::Markup), span("x*y*z", Kind::Code), span("`", Kind::Markup)]
        );
        assert_eq!(
            kinds("[site](https://a.b)"),
            [
                span("[", Kind::Markup),
                span("site", Kind::LinkText),
                span("](", Kind::Markup),
                span("https://a.b", Kind::Url),
                span(")", Kind::Markup),
            ]
        );
        assert_eq!(kinds("veja https://a.b/c.")[1], span("https://a.b/c", Kind::Url));
        assert_eq!(kinds("~~nao~~")[1], span("nao", Kind::Strike));
    }

    #[test]
    fn local_images_become_badges() {
        let badge = [
            span("!", Kind::ImageIcon),
            span("[", Kind::ImageHidden),
            span("Foto", Kind::ImageTitle),
            span("](a.png)", Kind::ImageHidden),
        ];
        assert_eq!(kinds("![Foto](a.png)"), badge);
        assert_eq!(kinds("# ![Foto](a.png)")[2..], badge);
        // Da web, é um link; dentro de código, é código.
        assert_eq!(kinds("![Foto](https://a.b/c.png)")[0], span("![", Kind::Markup));
        assert_eq!(kinds("`![Foto](a.png)`")[1], span("![Foto](a.png)", Kind::Code));

        let line = "nota ![Foto](a.png) fim";
        let mut styles = vec![0; line.len()];
        style_plain(line.as_bytes(), &mut styles);
        assert_eq!(styles[..5], [Kind::Text as u8; 5]);
        assert_eq!(styles[5], Kind::ImageIcon as u8);
        assert_eq!(styles[7], Kind::ImageTitle as u8);
        assert_eq!(styles[line.len() - 1], Kind::Text as u8);
    }

    #[test]
    fn code_blocks_span_lines() {
        let (open, state) = spans("```rust\r\n", 0);
        assert_eq!(open, [span("```rust\r\n", Kind::Fence)]);
        let (inside, state) = spans("# não é título\n", state);
        assert_eq!(inside, [span("# não é título\n".bytes().map(|b| b as char).collect::<String>().as_str(), Kind::Fence)]);
        assert_ne!(state, 0);
        // Uma cerca menor não fecha o bloco.
        assert_ne!(spans("~~~", state).1, 0);
        assert_eq!(spans("```", state).1, 0);
        let (_, tilde) = spans("~~~~", 0);
        assert_ne!(spans("```", tilde).1, 0);
        assert_eq!(spans("~~~~~", tilde).1, 0);
    }

    #[test]
    fn styling_never_panics_on_odd_input() {
        for line in ["", "*", "**", "[", "](", "![", "<", "<a b>", "`", "\\", "1.", "> > >", "_a_b_", "***x***", "[a](b"] {
            let mut styles = vec![0; line.len()];
            style_line(line.as_bytes(), 0, &mut styles);
        }
    }

    fn palette() -> Palette {
        Palette { text: 0x000000, dim: 0x808080, link: 0xFF0000, code_back: 0xEEEEEE, border: 0xCCCCCC, background: 0xFFFFFF }
    }

    #[test]
    fn rtf_has_the_structure() {
        let md = "# Título\n\nTexto **forte**, *leve* e `código`.\n\n- um\n- [x] dois\n\n1. a\n2. b\n\n\
                  > citação\n\n```\nfn x() {}\n```\n\n| A | B |\n|:-:|--:|\n| 1 | 2 |\n\n---\n\n[link](https://x.y) ![img](a.png)\n";
        let rtf = to_rtf(md, &palette(), 9000);
        assert!(rtf.starts_with("{\\rtf1") && rtf.ends_with('}'));
        assert_eq!(rtf.matches('{').count() - rtf.matches("\\{").count(), rtf.matches('}').count() - rtf.matches("\\}").count());
        for piece in [
            "T\\u237?tulo", "{\\b forte}", "{\\i leve}", "\\f1", "c\\u243?digo", "\\u8226?", "\\u9745?", "1.", "2.",
            "cita\\u231?\\u227?o", "fn x() \\{\\}", "\\qc", "\\qr", "\\row", "HYPERLINK \"https://x.y\"", "HYPERLINK \"a.png\"",
            "[img]",
        ] {
            assert!(rtf.contains(piece), "falta {piece} em {rtf}");
        }
        assert_eq!(rtf.matches("\\row").count(), 5, "tabela (2), código, linha e citação");
    }

    #[test]
    fn underline_tags_become_underline() {
        let rtf = to_rtf("a <u>sub</u> b </u>", &palette(), 9000);
        assert!(rtf.contains(r"\ul sub\ulnone  b \ulnone"), "{rtf}");
    }

    #[test]
    fn rtf_escapes_and_survives_odd_input() {
        assert!(to_rtf("a\\{b}", &palette(), 9000).contains("a\\{b\\}"));
        assert!(to_rtf("😀", &palette(), 9000).contains("\\u-10179?\\u-8704?"));
        for md in ["", "-", "|a|\n|-|", "```", "> - [ ] x\n>   1. y", "<div>\nx\n</div>", "* \n*"] {
            let rtf = to_rtf(md, &palette(), 9000);
            assert!(rtf.ends_with('}'));
        }
    }

    #[test]
    fn urls_are_decoded() {
        assert_eq!(decode_url("docs/meu%20arquivo%C3%A9.md"), "docs/meu arquivoé.md");
        assert_eq!(decode_url("100%"), "100%");
        assert_eq!(decode_url("%zz%4"), "%zz%4");
    }

    #[test]
    fn markdown_extensions() {
        assert!(is_markdown("C:\\a\\LEIA.MD".as_ref()));
        assert!(is_markdown("notas.markdown".as_ref()));
        assert!(!is_markdown("notas.txt".as_ref()));
        assert!(!is_markdown("md".as_ref()));
    }
}
