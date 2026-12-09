//! Imagens no texto. Uma imagem é guardada como no Markdown, `![título](caminho)`, nos `.md` e
//! também nos `.txt`; o editor a mostra como um selo com o título. Aqui fica o que não depende
//! do Windows: reconhecer a referência, montá-la e reescrever caminhos.

use crate::markdown::decode_url;
use std::ops::Range;
use std::path::Path;

/// Extensões aceitas como imagem ao arrastar, colar ou inserir.
const EXTENSIONS: [&str; 10] = ["png", "jpg", "jpeg", "jfif", "gif", "bmp", "tif", "tiff", "ico", "webp"];

/// `![título](caminho)` numa linha. As posições são em bytes da linha.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    /// O `!`.
    pub start: usize,
    pub title: Range<usize>,
    /// O que está entre os parênteses.
    pub target: Range<usize>,
    /// Logo depois do `)`.
    pub end: usize,
}

/// A referência que começa em `i` (no `!`) e termina antes de `end`. Só valem caminhos de
/// arquivo: imagens da web continuam sendo links comuns.
pub fn parse(text: &[u8], i: usize, end: usize) -> Option<Reference> {
    let end = end.min(text.len());
    if i + 1 >= end || text[i] != b'!' || text[i + 1] != b'[' {
        return None;
    }
    let close = matching(text, i + 1, end, b'[', b']')?;
    if close + 1 >= end || text[close + 1] != b'(' {
        return None;
    }
    let shut = matching(text, close + 1, end, b'(', b')')?;
    let target = std::str::from_utf8(&text[close + 2..shut]).ok()?;
    if !is_local(target) {
        return None;
    }
    Some(Reference { start: i, title: i + 2..close, target: close + 2..shut, end: shut + 1 })
}

/// Todas as referências da linha, fora de qualquer outra sintaxe (usado nos `.txt`).
pub fn all(line: &[u8]) -> Vec<Reference> {
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(offset) = line[i..].windows(2).position(|pair| pair == b"![") {
        match parse(line, i + offset, line.len()) {
            Some(reference) => {
                i = reference.end;
                found.push(reference);
            }
            None => i += offset + 1,
        }
    }
    found
}

/// Posição do `shut` que fecha o `open` em `i`, na mesma linha.
fn matching(text: &[u8], i: usize, end: usize, open: u8, shut: u8) -> Option<usize> {
    let mut depth = 0;
    let mut j = i;
    while j < end {
        match text[j] {
            b'\\' => j += 1,
            b'\r' | b'\n' => return None,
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

/// Caminho de arquivo, e não endereço da web ou âncora.
fn is_local(target: &str) -> bool {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    !target.is_empty()
        && !target.starts_with('#')
        && (lower.starts_with("file:") || !(lower.contains("://") || lower.starts_with("data:") || lower.starts_with("mailto:")))
}

/// O caminho escrito na referência: sem os `<>`, sem o título opcional (`"..."`) e sem os `%20`.
pub fn path_of(target: &str) -> String {
    let target = target.trim();
    let raw = match target.strip_prefix('<') {
        Some(rest) => rest.split('>').next().unwrap_or(rest),
        None => target.split(char::is_whitespace).next().unwrap_or(target),
    };
    let raw = raw.strip_prefix("file:///").unwrap_or(raw);
    decode_url(raw)
}

/// Monta a referência. O título não pode ter colchetes nem quebras, que a desmontariam.
pub fn markup(title: &str, path: &str) -> String {
    let title: String = title
        .chars()
        .map(|c| match c {
            '[' => '(',
            ']' => ')',
            '\r' | '\n' | '\t' => ' ',
            c => c,
        })
        .filter(|&c| c != '\\')
        .collect();
    format!("![{}]({})", title.trim(), encode(path))
}

/// Caminho escrito como no Markdown: barras normais e os caracteres que atrapalhariam em `%XX`.
pub fn encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '\\' => out.push('/'),
            ' ' | '%' | '(' | ')' | '<' | '>' | '[' | ']' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn is_image(path: &Path) -> bool {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    extension.is_some_and(|e| EXTENSIONS.contains(&e.as_str()))
}

/// Troca o caminho das referências para o que `change` devolver (`None` mantém). Devolve o
/// texto novo, ou `None` se nada mudou.
pub fn rewrite(text: &str, mut change: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let mut copied = 0;
        for reference in all(line.as_bytes()) {
            let target = &line[reference.target.clone()];
            if let Some(new) = change(target).filter(|new| new != target) {
                out.push_str(&line[copied..reference.target.start]);
                out.push_str(&new);
                copied = reference.target.end;
                changed = true;
            }
        }
        out.push_str(&line[copied..]);
    }
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_local_images_only() {
        let line = b"a ![Foto da praia](imagens/praia%201.png) b";
        let found = parse(line, 2, line.len()).unwrap();
        assert_eq!(&line[found.title.clone()], b"Foto da praia");
        assert_eq!(&line[found.target.clone()], b"imagens/praia%201.png");
        assert_eq!(found.end, line.len() - 2);
        assert_eq!(path_of("imagens/praia%201.png"), "imagens/praia 1.png");

        for web in ["![a](https://x.y/a.png)", "![a](data:image/png;base64,AA)", "![a](#topo)", "![a]()", "![a](b", "!a](b)"] {
            assert_eq!(parse(web.as_bytes(), 0, web.len()), None, "{web}");
        }
        assert!(parse(b"![a](file:///C:/x.png)", 0, 22).is_some());
        assert_eq!(path_of("file:///C:/a%20b.png"), "C:/a b.png");
        assert_eq!(path_of("<a b.png> \"título\""), "a b.png");
        assert_eq!(path_of("a.png \"título\""), "a.png");
        // Colchetes e parênteses equilibrados, e escapados, fazem parte do texto.
        let nested = b"![a [b] \\]](c(1).png)";
        let found = parse(nested, 0, nested.len()).unwrap();
        assert_eq!(found.end, nested.len());
        // A referência não atravessa a linha.
        assert_eq!(parse(b"![a\n](b.png)", 0, 12), None);
    }

    #[test]
    fn all_skips_broken_references() {
        let line = b"![x ![a](a.png) e ![b](b.gif)! ![c](";
        let found = all(line);
        assert_eq!(found.len(), 2);
        assert_eq!(&line[found[0].title.clone()], b"a");
        assert_eq!(&line[found[1].title.clone()], b"b");
    }

    #[test]
    fn markup_survives_odd_names() {
        let text = markup("Foto [1]\\", r"C:\Minhas imagens\foto (1) 100%.png");
        assert_eq!(text, "![Foto (1)](C:/Minhas%20imagens/foto%20%281%29%20100%25.png)");
        let found = parse(text.as_bytes(), 0, text.len()).unwrap();
        assert_eq!(path_of(&text[found.target]), "C:/Minhas imagens/foto (1) 100%.png");
    }

    #[test]
    fn rewrite_changes_only_what_was_asked() {
        let text = "![a](a.png) e ![b](b.png)\n`![c](c.png)`\n";
        let new = rewrite(text, |target| (target == "b.png").then(|| "x/b.png".to_owned())).unwrap();
        assert_eq!(new, "![a](a.png) e ![b](x/b.png)\n`![c](c.png)`\n");
        assert_eq!(rewrite(text, |_| None), None);
    }

    #[test]
    fn image_extensions() {
        assert!(is_image(Path::new("a/B.PNG")));
        assert!(is_image(Path::new("foto.jpeg")));
        assert!(!is_image(Path::new("notas.txt")));
        assert!(!is_image(Path::new("png")));
    }
}
