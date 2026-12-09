//! Cores do Markdown no editor. Sem lexer, o Scintilla pede (SCN_STYLENEEDED) que o app
//! pinte o trecho que vai aparecer; pintamos linha a linha com `markdown::style_line`.

use super::send;
use crate::markdown::{style_line, Kind};
use crate::scintilla::*;
use std::ptr::null;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{COLORREF, HWND};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW};

/// Propriedade da janela que marca os editores que mostram Markdown.
const MARKDOWN: *const u16 = w!("BetterNotepadMarkdown");

pub unsafe fn is_markdown(edit: HWND) -> bool {
    !GetPropW(edit, MARKDOWN).is_null()
}

/// Liga ou desliga as cores. Só repinta se mudou; devolve se mudou.
pub unsafe fn set_markdown(edit: HWND, on: bool) -> bool {
    if is_markdown(edit) == on {
        return false;
    }
    if on {
        SetPropW(edit, MARKDOWN, 1 as _);
    } else {
        RemovePropW(edit, MARKDOWN);
    }
    send(edit, SCI_CLEARDOCUMENTSTYLE, 0, 0);
    send(edit, SCI_STARTSTYLING, 0, 0);
    InvalidateRect(edit, null(), 0);
    true
}

/// Pinta do último ponto pintado até `end`. Cada linha guarda (SCI_SETLINESTATE) se termina
/// dentro de um bloco de código, para a seguinte começar certo.
pub unsafe fn style_needed(edit: HWND, end: isize) {
    let first = send(edit, SCI_LINEFROMPOSITION, send(edit, SCI_GETENDSTYLED, 0, 0) as usize, 0);
    let start = send(edit, SCI_POSITIONFROMLINE, first as usize, 0);
    let last = send(edit, SCI_LINEFROMPOSITION, end.max(start) as usize, 0);
    let stop = if last + 1 < send(edit, SCI_GETLINECOUNT, 0, 0) {
        send(edit, SCI_POSITIONFROMLINE, last as usize + 1, 0)
    } else {
        send(edit, SCI_GETLENGTH, 0, 0)
    };
    let len = (stop - start).max(0) as usize;
    send(edit, SCI_STARTSTYLING, start as usize, 0);
    let mut styles = vec![Kind::Text as u8; len];
    if is_markdown(edit) && len > 0 {
        let pointer = send(edit, SCI_GETRANGEPOINTER, start as usize, len as isize) as *const u8;
        let text = std::slice::from_raw_parts(pointer, len).to_vec();
        let mut state = if first > 0 { send(edit, SCI_GETLINESTATE, first as usize - 1, 0) as i32 } else { 0 };
        let (mut offset, mut line) = (0, first as usize);
        for chunk in text.split_inclusive(|&b| b == b'\n') {
            state = style_line(chunk, state, &mut styles[offset..offset + chunk.len()]);
            send(edit, SCI_SETLINESTATE, line, state as isize);
            offset += chunk.len();
            line += 1;
        }
    }
    send(edit, SCI_SETSTYLINGEX, len, styles.as_ptr() as isize);
}

/// Cores de cada estilo. Chame depois de SCI_STYLECLEARALL, que as apaga.
pub unsafe fn define_styles(edit: HWND, dark: bool, background: COLORREF, code_back: COLORREF) {
    let pick = |light: COLORREF, dark_color: COLORREF| if dark { dark_color } else { light };
    let markup = pick(0x999999, 0x7A7A7A);
    for kind in Kind::ALL {
        let (color, bold, italic, underline) = match kind {
            Kind::Text => continue,
            Kind::Heading => (pick(0xAE5005, 0xD69C56), true, false, false),
            Kind::Emphasis => (COLORREF::MAX, false, true, false),
            Kind::Strong => (COLORREF::MAX, true, false, false),
            Kind::Code | Kind::Fence => (pick(0x1515A3, 0x7891CE), false, false, false),
            Kind::LinkText => (pick(0xDA6909, 0xFFC14F), false, false, false),
            Kind::Url => (pick(0x81776E, 0xA19891), false, false, true),
            Kind::Quote => (pick(0x6A6057, 0x55996A), false, true, false),
            Kind::ListMarker => (pick(0x003895, 0xE69667), true, false, false),
            Kind::Markup | Kind::Strike => (markup, false, false, false),
        };
        let style = kind as usize;
        if color != COLORREF::MAX {
            send(edit, SCI_STYLESETFORE, style, color as isize);
        }
        send(edit, SCI_STYLESETBOLD, style, bold as isize);
        send(edit, SCI_STYLESETITALIC, style, italic as isize);
        send(edit, SCI_STYLESETUNDERLINE, style, underline as isize);
        let fence = kind == Kind::Fence;
        send(edit, SCI_STYLESETBACK, style, if fence { code_back } else { background } as isize);
        send(edit, SCI_STYLESETEOLFILLED, style, fence as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::editor;
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, WS_POPUP};

    const SCI_GETSTYLEAT: u32 = 2010;

    fn style_at(edit: HWND, text: &str, needle: &str) -> u8 {
        let at = text.find(needle).unwrap() + text[..text.find(needle).unwrap()].matches('\n').count();
        unsafe { send(edit, SCI_GETSTYLEAT, at, 0) as u8 }
    }

    #[test]
    fn styles_follow_edits_across_lines() {
        unsafe {
            let edit = editor::create(null_mut(), WS_POPUP);
            set_markdown(edit, true);
            let text = "# Titulo\n\n```\n# dentro\n```\nfim *leve*";
            editor::set_text(edit, text);
            style_needed(edit, editor::length(edit) as isize);
            assert_eq!(style_at(edit, text, "Titulo"), Kind::Heading as u8);
            assert_eq!(style_at(edit, text, "# dentro"), Kind::Fence as u8);
            assert_eq!(style_at(edit, text, "fim"), Kind::Text as u8);
            assert_eq!(style_at(edit, text, "leve"), Kind::Emphasis as u8);

            // Apagar a cerca que abre o bloco muda o estilo das linhas de baixo.
            let fence = text.replace('\n', "\r\n").find("```").unwrap();
            send(edit, SCI_SETTARGETRANGE, fence, (fence + 3) as isize);
            send(edit, SCI_REPLACETARGET, 0, c"".as_ptr() as isize);
            style_needed(edit, editor::length(edit) as isize);
            let text = editor::get_text(edit);
            assert_eq!(style_at(edit, &text, "# dentro"), Kind::Markup as u8);
            assert_eq!(style_at(edit, &text, "fim"), Kind::Fence as u8);

            set_markdown(edit, false);
            style_needed(edit, editor::length(edit) as isize);
            assert_eq!(style_at(edit, &text, "Titulo"), Kind::Text as u8);
            DestroyWindow(edit);
        }
    }
}
