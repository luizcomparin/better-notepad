//! Formatação de Markdown pela barra de ferramentas: cada ação escreve (ou tira) a sintaxe
//! nas linhas que contêm a seleção. Funções puras, sobre o texto dessas linhas.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Heading(u8),
    Bullet,
    Numbered,
    Task,
    Quote,
    Link,
    Image,
    Table,
    CodeBlock,
    Rule,
}

/// Resultado: o novo texto das linhas e a seleção dentro dele, em bytes.
#[derive(Debug, PartialEq)]
pub struct Edited {
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
}

/// Aplica `action` a `block`, que são as linhas inteiras (sem a quebra da última) em que está
/// a seleção `start..end`. `eol` é a quebra de linha do texto.
pub fn apply(action: Action, block: &str, start: usize, end: usize, eol: &str) -> Edited {
    match action {
        Action::Bold => toggle_inline(block, start, end, "**", "**"),
        Action::Italic => toggle_inline(block, start, end, "*", "*"),
        Action::Underline => toggle_inline(block, start, end, "<u>", "</u>"),
        Action::Strike => toggle_inline(block, start, end, "~~", "~~"),
        Action::Code => toggle_inline(block, start, end, "`", "`"),
        Action::Heading(_) | Action::Bullet | Action::Numbered | Action::Task | Action::Quote => {
            toggle_lines(action, block, start, end, eol)
        }
        Action::Link | Action::Image => link(action == Action::Image, block, start, end),
        Action::CodeBlock => code_block(block, eol),
        Action::Table => {
            let table = ["| Coluna 1 | Coluna 2 |", "| -------- | -------- |", "|          |          |"].join(eol);
            let edited = append_block(block, eol, &table);
            // Já deixa o primeiro título selecionado, para trocar digitando.
            let at = edited.text.len() - table.len() + 2;
            Edited { anchor: at, caret: at + "Coluna 1".len(), ..edited }
        }
        Action::Rule => append_block(block, eol, "---"),
    }
}

// ---------- Dentro da linha ----------

/// `**` logo antes ou depois da seleção, que não é parte de `***`.
fn is_double_star_before(text: &str) -> bool {
    text.ends_with("**") && !text.ends_with("***")
}

fn is_double_star_after(text: &str) -> bool {
    text.starts_with("**") && !text.starts_with("***")
}

fn toggle_inline(block: &str, start: usize, end: usize, open: &str, close: &str) -> Edited {
    // Espaços nas pontas ficam fora dos marcadores: `** a **` não é negrito.
    let selected = &block[start..end];
    let start = start + (selected.len() - selected.trim_start().len());
    let end = (end - (selected.len() - selected.trim_end().len())).max(start);
    let (before, selected, after) = (&block[..start], &block[start..end], &block[end..]);
    let italic = open == "*";
    let inside = selected.len() >= open.len() + close.len()
        && selected.starts_with(open)
        && selected.ends_with(close)
        && !(italic && is_double_star_after(selected) && is_double_star_before(selected));
    if inside {
        let inner = &selected[open.len()..selected.len() - close.len()];
        return Edited { text: [before, inner, after].concat(), anchor: start, caret: start + inner.len() };
    }
    let around = before.ends_with(open)
        && after.starts_with(close)
        && !(italic && is_double_star_before(before) && is_double_star_after(after));
    if around {
        let before = &before[..before.len() - open.len()];
        let text = [before, selected, &after[close.len()..]].concat();
        return Edited { text, anchor: before.len(), caret: before.len() + selected.len() };
    }
    let text = [before, open, selected, close, after].concat();
    Edited { text, anchor: start + open.len(), caret: end + open.len() }
}

// ---------- Linhas inteiras ----------

/// Marcador no começo da linha, depois do recuo.
#[derive(Clone, Copy, PartialEq)]
enum Marker {
    None,
    Heading(u8),
    Bullet,
    Numbered,
    Task,
}

/// Recuo, marcador e tamanho do marcador (espaço incluído).
fn marker_of(line: &str) -> (usize, Marker, usize) {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && rest[hashes..].starts_with(' ') {
        return (indent, Marker::Heading(hashes as u8), hashes + 1);
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(task) = rest.strip_prefix(bullet) {
            if ["[ ] ", "[x] ", "[X] "].iter().any(|box_| task.starts_with(box_)) {
                return (indent, Marker::Task, 6);
            }
            return (indent, Marker::Bullet, 2);
        }
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
        return (indent, Marker::Numbered, digits + 2);
    }
    (indent, Marker::None, 0)
}

fn toggle_lines(action: Action, block: &str, start: usize, end: usize, eol: &str) -> Edited {
    let lines: Vec<&str> = block.split(eol).collect();
    let blank = |line: &&str| line.trim().is_empty();
    let all_blank = lines.iter().all(blank);
    let targeted = |line: &&str| all_blank || !blank(line);
    let has = |line: &&str| match action {
        Action::Quote => line.starts_with('>'),
        Action::Heading(level) => marker_of(line).1 == Marker::Heading(level),
        Action::Bullet => marker_of(line).1 == Marker::Bullet,
        Action::Numbered => marker_of(line).1 == Marker::Numbered,
        _ => marker_of(line).1 == Marker::Task,
    };
    let remove = lines.iter().filter(|line| targeted(line)).all(has);
    let mut number = 0;
    let new_lines: Vec<String> = lines
        .iter()
        .map(|line| {
            if !targeted(line) {
                return line.to_string();
            }
            if action == Action::Quote {
                return match (remove, line.strip_prefix("> ").or(line.strip_prefix('>'))) {
                    (true, Some(rest)) => rest.to_owned(),
                    _ => format!("> {line}"),
                };
            }
            let (indent, _, len) = marker_of(line);
            let content = &line[indent + len..];
            if remove {
                return format!("{}{content}", &line[..indent]);
            }
            number += 1;
            let marker = match action {
                Action::Heading(level) => format!("{} ", "#".repeat(level as usize)),
                Action::Bullet => "- ".to_owned(),
                Action::Numbered => format!("{number}. "),
                _ => "- [ ] ".to_owned(),
            };
            format!("{}{marker}{content}", &line[..indent])
        })
        .collect();
    let text = new_lines.join(eol);
    if lines.len() == 1 {
        // Uma linha só: o cursor fica onde estava no texto.
        let delta = text.len() as isize - block.len() as isize;
        let (indent, _, len) = marker_of(&text);
        let floor = if action == Action::Quote { 0 } else { indent + len };
        let shift = |p: usize| ((p as isize + delta).max(floor as isize) as usize).min(text.len());
        return Edited { anchor: shift(start), caret: shift(end), text };
    }
    Edited { anchor: 0, caret: text.len(), text }
}

// ---------- Inserções ----------

fn link(image: bool, block: &str, start: usize, end: usize) -> Edited {
    let selected = &block[start..end];
    let bang = if image { "!" } else { "" };
    let url = selected.starts_with("http://") || selected.starts_with("https://") || selected.starts_with("www.");
    let (inserted, caret) = if url {
        // Endereço selecionado: falta o nome, e o cursor vai para os colchetes.
        (format!("{bang}[]({selected})"), bang.len() + 1)
    } else if selected.is_empty() {
        (format!("{bang}[]()"), bang.len() + 1)
    } else {
        // Nome selecionado: falta o endereço.
        (format!("{bang}[{selected}]()"), bang.len() + selected.len() + 3)
    };
    let text = [&block[..start], &inserted, &block[end..]].concat();
    Edited { anchor: start + caret, caret: start + caret, text }
}

/// Cerca as linhas com ``` ou, se já estiverem cercadas, tira a cerca.
fn code_block(block: &str, eol: &str) -> Edited {
    let lines: Vec<&str> = block.split(eol).collect();
    if lines.len() >= 2 && lines[0].trim_start().starts_with("```") && lines[lines.len() - 1].trim() == "```" {
        let text = lines[1..lines.len() - 1].join(eol);
        return Edited { anchor: 0, caret: text.len(), text };
    }
    if block.trim().is_empty() {
        let text = format!("```{eol}{eol}```");
        let at = 3 + eol.len();
        return Edited { text, anchor: at, caret: at };
    }
    let text = format!("```{eol}{block}{eol}```");
    let at = 3 + eol.len();
    Edited { anchor: at, caret: at + block.len(), text }
}

/// Põe `inserted` numa linha própria: no lugar da linha atual, se estiver vazia, ou depois
/// dela, separado por uma linha em branco (sem ela, `---` viraria um título).
fn append_block(block: &str, eol: &str, inserted: &str) -> Edited {
    let text = if block.trim().is_empty() { inserted.to_owned() } else { format!("{block}{eol}{eol}{inserted}") };
    Edited { anchor: text.len(), caret: text.len(), text }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aplica a ação a um texto com a seleção marcada por `[` e `]` (ou só `|`, um cursor),
    /// e devolve o resultado marcado do mesmo jeito.
    fn run(action: Action, marked: &str) -> String {
        let (start, end, block) = match marked.find('|') {
            Some(at) => (at, at, marked.replacen('|', "", 1)),
            None => {
                let start = marked.find('[').unwrap();
                let end = marked.find(']').unwrap() - 1;
                (start, end, marked.replacen('[', "", 1).replacen(']', "", 1))
            }
        };
        let edited = apply(action, &block, start, end, "\n");
        let (low, high) = (edited.anchor.min(edited.caret), edited.anchor.max(edited.caret));
        if low == high {
            format!("{}|{}", &edited.text[..low], &edited.text[low..])
        } else {
            format!("{}[{}]{}", &edited.text[..low], &edited.text[low..high], &edited.text[high..])
        }
    }

    #[test]
    fn inline_markers_toggle() {
        assert_eq!(run(Action::Bold, "um [dois] tres"), "um **[dois]** tres");
        assert_eq!(run(Action::Bold, "um **[dois]** tres"), "um [dois] tres");
        assert_eq!(run(Action::Bold, "um [**dois**] tres"), "um [dois] tres");
        assert_eq!(run(Action::Bold, "um[ dois ]tres"), "um **[dois]** tres");
        assert_eq!(run(Action::Bold, "a | b"), "a **|** b");
        assert_eq!(run(Action::Italic, "**[x]**"), "***[x]***");
        assert_eq!(run(Action::Italic, "***[x]***"), "**[x]**");
        assert_eq!(run(Action::Italic, "*[x]*"), "[x]");
        assert_eq!(run(Action::Underline, "[sub]"), "<u>[sub]</u>");
        assert_eq!(run(Action::Underline, "<u>[sub]</u>"), "[sub]");
        assert_eq!(run(Action::Strike, "[x]"), "~~[x]~~");
        assert_eq!(run(Action::Code, "use [cargo]"), "use `[cargo]`");
        assert_eq!(run(Action::Bold, "çã [ção] é"), "çã **[ção]** é");
    }

    #[test]
    fn line_markers_toggle_and_replace_each_other() {
        assert_eq!(run(Action::Heading(2), "Tí|tulo"), "## Tí|tulo");
        assert_eq!(run(Action::Heading(2), "## Tí|tulo"), "Tí|tulo");
        assert_eq!(run(Action::Heading(1), "## Tí|tulo"), "# Tí|tulo");
        assert_eq!(run(Action::Bullet, "|"), "- |");
        assert_eq!(run(Action::Bullet, "[um\n\ndois]"), "[- um\n\n- dois]");
        assert_eq!(run(Action::Numbered, "[- um\n- dois]"), "[1. um\n2. dois]");
        assert_eq!(run(Action::Numbered, "[1. um\n2. dois]"), "[um\ndois]");
        assert_eq!(run(Action::Task, "  - it|em"), "  - [ ] it|em");
        assert_eq!(run(Action::Task, "- [x] it|em"), "it|em");
        assert_eq!(run(Action::Quote, "[a\nb]"), "[> a\n> b]");
        assert_eq!(run(Action::Quote, "[> a\n>b]"), "[a\nb]");
        // Com o cursor dentro do marcador, ele vai para o começo do texto.
        assert_eq!(run(Action::Bullet, "# |x"), "- |x");
    }

    #[test]
    fn insertions() {
        assert_eq!(run(Action::Link, "veja [site] aqui"), "veja [site](|) aqui");
        assert_eq!(run(Action::Link, "[https://a.b]"), "[|](https://a.b)");
        assert_eq!(run(Action::Image, "|"), "![|]()");
        assert_eq!(run(Action::CodeBlock, "|"), "```\n|\n```");
        assert_eq!(run(Action::CodeBlock, "[a\nb]"), "```\n[a\nb]\n```");
        assert_eq!(run(Action::CodeBlock, "[```\na\n```]"), "[a]");
        assert_eq!(run(Action::Rule, "texto|"), "texto\n\n---|");
        assert_eq!(run(Action::Rule, "|"), "---|");
        assert_eq!(
            run(Action::Table, "|"),
            "| [Coluna 1] | Coluna 2 |\n| -------- | -------- |\n|          |          |"
        );
    }
}
