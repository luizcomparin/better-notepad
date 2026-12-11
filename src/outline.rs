//! Sumário: os títulos do texto (linhas que começam com `#`, `##`...), em qualquer arquivo.
//! Segue as mesmas regras das cores do Markdown (`markdown::style_line`): até três espaços antes,
//! de um a seis `#` seguidos de espaço, e nada dentro de blocos de código. Portátil.

use pulldown_cmark::{Event, Parser};

#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// De 1 (`#`) a 6 (`######`).
    pub level: u8,
    pub title: String,
    /// Linha do título, a partir de 0.
    pub line: usize,
}

/// Os títulos do texto, na ordem. Títulos vazios ficam de fora. Nos arquivos de Markdown
/// (`markdown`), o título vem sem a formatação (`**Cuidados**` vira `Cuidados`), como aparece na
/// visão formatada; nos outros, como foi escrito.
pub fn headings(text: &[u8], markdown: bool) -> Vec<Heading> {
    let mut list = Vec::new();
    // Bloco de código aberto: o caractere e a quantidade que o fecham.
    let mut fence: Option<(u8, usize)> = None;
    for (line, raw) in lines(text).enumerate() {
        let indent = raw.iter().take_while(|&&b| b == b' ').count();
        if indent <= 3 {
            let rest = &raw[indent..];
            let mark = rest.first().copied().filter(|&b| b == b'`' || b == b'~');
            let count = mark.map_or(0, |m| rest.iter().take_while(|&&b| b == m).count());
            match (fence, mark) {
                (Some((open, needed)), Some(m)) if m == open && count >= needed => {
                    if rest[count..].iter().all(u8::is_ascii_whitespace) {
                        fence = None;
                    }
                    continue;
                }
                (None, Some(m)) if count >= 3 && !(m == b'`' && rest[count..].contains(&b'`')) => {
                    fence = Some((m, count));
                    continue;
                }
                _ => {}
            }
        }
        if fence.is_some() || indent > 3 {
            continue;
        }
        let rest = &raw[indent..];
        let hashes = rest.iter().take_while(|&&b| b == b'#').count();
        if !(1..=6).contains(&hashes) || rest.get(hashes).is_some_and(|&b| b != b' ' && b != b'\t') {
            continue;
        }
        let raw_title = String::from_utf8_lossy(&rest[hashes..]);
        let title = closing_removed(raw_title.trim());
        let title = if markdown { plain(title) } else { title.to_owned() };
        if !title.is_empty() {
            list.push(Heading { level: hashes as u8, title, line });
        }
    }
    list
}

/// As linhas, sem a quebra, contadas como o editor conta: "\r\n", "\n" e também "\r" sozinho.
fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        match text.iter().position(|&b| b == b'\n' || b == b'\r') {
            Some(end) => {
                let skip = if text[end] == b'\r' && text.get(end + 1) == Some(&b'\n') { 2 } else { 1 };
                rest = Some(&text[end + skip..]);
                Some(&text[..end])
            }
            None => {
                rest = None;
                Some(text)
            }
        }
    })
}

/// Tira a sequência opcional de `#` do fim (`## Título ##`), que o Markdown não mostra.
fn closing_removed(title: &str) -> &str {
    let without = title.trim_end_matches('#');
    if without.len() == title.len() {
        title
    } else if without.is_empty() {
        ""
    } else if without.ends_with([' ', '\t']) {
        without.trim_end()
    } else {
        title
    }
}

/// Só o texto, sem a formatação do Markdown.
fn plain(title: &str) -> String {
    let mut text = String::new();
    for event in Parser::new(title) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    text.trim().to_owned()
}

/// Índice do título em que está a linha `line` (o último que começa nela ou antes).
pub fn section_at(headings: &[Heading], line: usize) -> Option<usize> {
    headings.partition_point(|h| h.line <= line).checked_sub(1)
}

/// Onde cada título aparece num texto formatado, dividido em parágrafos (`paragraphs`: começo e
/// texto de cada um, na ordem). Cada título é o próximo parágrafo com o mesmo texto depois do
/// anterior achado; `None` se não houver.
pub fn locate<'a>(headings: &[Heading], paragraphs: impl IntoIterator<Item = (i32, &'a str)>) -> Vec<Option<i32>> {
    let paragraphs: Vec<(i32, &str)> = paragraphs.into_iter().collect();
    let mut next = 0;
    headings
        .iter()
        .map(|heading| {
            let found = paragraphs[next..].iter().position(|(_, text)| text.trim() == heading.title)?;
            next += found + 1;
            Some(paragraphs[next - 1].0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(text: &str, markdown: bool) -> Vec<(u8, String, usize)> {
        headings(text.as_bytes(), markdown).into_iter().map(|h| (h.level, h.title, h.line)).collect()
    }

    #[test]
    fn finds_headings_by_level() {
        let text = "# Um\r\ntexto\r\n## Dois\r\n   ### Três ###\r\n####### sete\r\n#sem espaço\r\n    # recuado\r\n#\r\n###### Seis";
        let expected = vec![
            (1, "Um".to_owned(), 0),
            (2, "Dois".to_owned(), 2),
            (3, "Três".to_owned(), 3),
            (6, "Seis".to_owned(), 8),
        ];
        assert_eq!(titles(text, false), expected);
    }

    #[test]
    fn counts_lines_like_the_editor() {
        let lines: Vec<usize> = headings(b"# A\r\n\n# B\r# C\r\n\r# D", false).into_iter().map(|h| h.line).collect();
        assert_eq!(lines, [0, 2, 3, 5]);
    }

    #[test]
    fn ignores_code_blocks() {
        let text = "# Fora\n```\n# dentro\n~~~\n# ainda dentro\n```\n## Depois\n~~~\n# x\n~~~~\n# Fim\n~~~~\n# curta não fecha\n~~~\n";
        let found: Vec<String> = titles(text, true).into_iter().map(|t| t.1).collect();
        assert_eq!(found, ["Fora", "Depois", "Fim"]);
    }

    #[test]
    fn markdown_titles_lose_the_formatting() {
        assert_eq!(titles("# **Cuidados** com `rega`", true)[0].1, "Cuidados com rega");
        assert_eq!(titles("# [PPFD](x.md) ideal", true)[0].1, "PPFD ideal");
        // Fora do Markdown, como foi escrito.
        assert_eq!(titles(r"# C:\_pasta\**", false)[0].1, r"C:\_pasta\**");
        assert_eq!(titles("# C# e F#", false)[0].1, "C# e F#");
    }

    #[test]
    fn section_follows_the_line() {
        let list = headings(b"intro\n# A\ntexto\n## B\n", false);
        assert_eq!(section_at(&list, 0), None);
        assert_eq!(section_at(&list, 1), Some(0));
        assert_eq!(section_at(&list, 2), Some(0));
        assert_eq!(section_at(&list, 9), Some(1));
    }

    #[test]
    fn locates_headings_in_order() {
        let list = headings(b"# A\n## B\n# A\n# Perdido", false);
        let paragraphs = [(0, "A"), (2, "texto A"), (9, "B"), (11, " A "), (14, "A")];
        assert_eq!(locate(&list, paragraphs), [Some(0), Some(9), Some(11), None]);
    }
}
