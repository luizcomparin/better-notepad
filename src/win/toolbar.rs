//! Barra de formatação do Markdown, logo abaixo das abas. Fica sempre à mostra, para a janela não
//! pular ao trocar de aba; fora do Markdown, os botões ficam desabilitados, menos o do sumário, que
//! vale para qualquer arquivo. Cada botão dispara um comando de `win.rs`, o mesmo do menu e dos
//! atalhos.

use super::{command, outline, preview, scale, tabs, theme, wide, Ui};
use super::{
    MD_BOLD, MD_BULLET, MD_CODE, MD_CODE_BLOCK, MD_H1, MD_H2, MD_H3, MD_IMAGE, MD_ITALIC, MD_LINK, MD_NUMBERED,
    MD_QUOTE, MD_RULE, MD_STRIKE, MD_TABLE, MD_TASK, MD_UNDERLINE, OUTLINE, PREVIEW,
};
use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

enum Icon {
    /// Caractere da fonte de símbolos do Windows (Segoe MDL2 Assets).
    Glyph(char),
    Text(&'static str),
}

/// Comando, ícone e dica. Comando 0 é um separador.
const BUTTONS: [(u16, Icon, &str); 20] = [
    (MD_BOLD, Icon::Glyph('\u{E8DD}'), "Negrito (Ctrl+B)"),
    (MD_ITALIC, Icon::Glyph('\u{E8DB}'), "Itálico (Ctrl+I)"),
    (MD_UNDERLINE, Icon::Glyph('\u{E8DC}'), "Sublinhado (Ctrl+U)"),
    (MD_STRIKE, Icon::Glyph('\u{EDE0}'), "Tachado"),
    (MD_CODE, Icon::Text("</>"), "Código no meio do texto"),
    (0, Icon::Text(""), ""),
    (MD_H1, Icon::Text("H1"), "Título 1"),
    (MD_H2, Icon::Text("H2"), "Título 2"),
    (MD_H3, Icon::Text("H3"), "Título 3"),
    (0, Icon::Text(""), ""),
    (MD_BULLET, Icon::Glyph('\u{E8FD}'), "Lista"),
    (MD_NUMBERED, Icon::Text("1."), "Lista numerada"),
    (MD_TASK, Icon::Glyph('\u{E9D5}'), "Lista de tarefas"),
    (MD_QUOTE, Icon::Glyph('\u{E9B2}'), "Citação"),
    (0, Icon::Text(""), ""),
    (MD_LINK, Icon::Glyph('\u{E71B}'), "Link (Ctrl+K)"),
    (MD_IMAGE, Icon::Glyph('\u{EB9F}'), "Imagem"),
    (MD_TABLE, Icon::Glyph('\u{E80A}'), "Tabela"),
    (MD_CODE_BLOCK, Icon::Glyph('\u{E943}'), "Bloco de código"),
    (MD_RULE, Icon::Text("\u{2015}"), "Linha horizontal"),
];

/// O botão que alterna entre código e formatado vem depois dos de `BUTTONS`.
const TOGGLE: usize = BUTTONS.len();
/// O botão do sumário, na ponta direita, depois do de alternar.
const OUTLINE_BUTTON: usize = TOGGLE + 1;

thread_local! {
    static HOT: Cell<Option<usize>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<usize>> = const { Cell::new(None) };
    static TIP: Cell<HWND> = const { Cell::new(null_mut()) };
}

pub unsafe fn height(ui: Ui) -> i32 {
    scale(ui, 34)
}

/// Área de cada botão (`None` nos separadores), com a barra começando em `top`.
unsafe fn rects(ui: Ui, top: i32) -> Vec<Option<RECT>> {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let (size, gap) = (scale(ui, 28), scale(ui, 2));
    let y = top + (scale(ui, 34) - size) / 2;
    let mut x = scale(ui, 6);
    let mut rects: Vec<Option<RECT>> = BUTTONS
        .iter()
        .map(|(id, _, _)| {
            if *id == 0 {
                x += scale(ui, 10);
                return None;
            }
            let rect = RECT { left: x, top: y, right: x + size, bottom: y + size };
            x += size + gap;
            Some(rect)
        })
        .collect();
    let width = scale(ui, 120);
    let outline = (client.right - size - scale(ui, 6)).max(x + scale(ui, 10) + width + gap);
    let left = outline - gap - width;
    rects.push(Some(RECT { left, top: y, right: left + width, bottom: y + size }));
    rects.push(Some(RECT { left: outline, top: y, right: outline + size, bottom: y + size }));
    rects
}

fn hit(rects: &[Option<RECT>], x: i32, y: i32) -> Option<usize> {
    rects.iter().position(|r| r.is_some_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom))
}

unsafe fn redraw(ui: Ui) {
    let top = tabs::bottom(ui);
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    InvalidateRect(ui.main, &RECT { left: 0, top, right: client.right, bottom: top + height(ui) }, 0);
}

/// Fora do Markdown, só o botão do sumário funciona; com a visão formatada, também o de alternar.
unsafe fn enabled(index: usize) -> bool {
    index == OUTLINE_BUTTON || tabs::active_is_markdown() && (index == TOGGLE || !preview::is_shown())
}

pub unsafe fn paint(ui: Ui, dc: HDC) {
    let top = tabs::bottom(ui);
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let bar = RECT { left: 0, top: 0, right: client.right, bottom: height(ui) };
    let colors = theme::colors();
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, bar.right.max(1), bar.bottom);
    let old_bitmap = SelectObject(memory, bitmap);
    let text_font = GetCurrentObject(dc, OBJ_FONT as u32);
    let old_font = SelectObject(memory, text_font);
    let icons = CreateFontW(
        -scale(ui, 16), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0,
        w!("Segoe MDL2 Assets"),
    );
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &bar, colors.background);
    theme::fill(memory, &RECT { top: bar.bottom - 1, ..bar }, colors.line);
    let previewing = preview::is_shown();
    for (index, rect) in rects(ui, 0).into_iter().enumerate() {
        let Some(mut rect) = rect else {
            continue;
        };
        let on = enabled(index);
        // O do sumário fica marcado enquanto ele aparece.
        let marked = index == OUTLINE_BUTTON && outline::is_shown();
        if on && (marked || PRESSED.get() == Some(index) || HOT.get() == Some(index)) {
            theme::fill(memory, &rect, colors.line);
        }
        SetTextColor(memory, if on { colors.text } else { colors.disabled });
        let (font, label) = match BUTTONS.get(index) {
            Some((_, Icon::Glyph(glyph), _)) => (icons, glyph.to_string()),
            Some((_, Icon::Text(text), _)) => (text_font, text.to_string()),
            None if index == OUTLINE_BUTTON => (icons, "\u{E8BC}".to_owned()),
            None if previewing => (text_font, "\u{2190}  Editar código".to_owned()),
            None => (text_font, "Visualizar  \u{2192}".to_owned()),
        };
        SelectObject(memory, font);
        let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        DrawTextW(memory, wide(&label).as_ptr(), -1, &mut rect, flags);
    }
    BitBlt(dc, 0, top, bar.right, bar.bottom, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(icons);
    DeleteObject(bitmap);
    DeleteDC(memory);
}

/// Mouse sobre a barra. Devolve `false` se a mensagem não é dela.
pub unsafe fn mouse(ui: Ui, msg: u32, lparam: LPARAM) -> bool {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    let top = tabs::bottom(ui);
    let inside = y >= top && y < top + height(ui);
    // A barra de abas pode estar arrastando algo.
    if PRESSED.get().is_none() && (!inside || GetCapture() == ui.main) {
        if msg == WM_MOUSEMOVE && HOT.replace(None).is_some() {
            redraw(ui);
        }
        return false;
    }
    let index = hit(&rects(ui, top), x, y).filter(|&i| enabled(i));
    match msg {
        WM_MOUSEMOVE => {
            if HOT.replace(index) != index {
                // Fora do Markdown, as dicas só são criadas quando o mouse chega ao botão do sumário.
                if index.is_some() && TIP.get().is_null() {
                    create_tips(ui);
                    place(ui);
                }
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: ui.main,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
                redraw(ui);
            }
        }
        WM_LBUTTONDOWN => {
            if index.is_some() {
                PRESSED.set(index);
                SetCapture(ui.main);
                redraw(ui);
            }
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.take();
            ReleaseCapture();
            redraw(ui);
            if let Some(index) = pressed.filter(|&p| Some(p) == index) {
                let id = match BUTTONS.get(index) {
                    Some(button) => button.0,
                    None if index == OUTLINE_BUTTON => OUTLINE,
                    None => PREVIEW,
                };
                if !preview::is_shown() {
                    SetFocus(ui.edit());
                }
                command(ui, id);
            }
        }
        _ => {}
    }
    true
}

/// O mouse saiu da janela.
pub unsafe fn mouse_left(ui: Ui) {
    if HOT.replace(None).is_some() {
        redraw(ui);
    }
}

/// Atualiza as dicas que aparecem ao parar o mouse sobre os botões habilitados. Fora do Markdown só
/// o do sumário funciona, e a comctl32 só é carregada quando o mouse chega nele.
pub unsafe fn place(ui: Ui) {
    let top = tabs::bottom(ui);
    let visible = tabs::active_is_markdown();
    if TIP.get().is_null() {
        if !visible {
            return;
        }
        create_tips(ui);
    }
    for (index, rect) in rects(ui, top).into_iter().enumerate() {
        let mut info: TTTOOLINFOW = zeroed();
        info.cbSize = size_of::<TTTOOLINFOW>() as u32;
        info.hwnd = ui.main;
        info.uId = index;
        info.rect = rect.filter(|_| enabled(index)).unwrap_or(zeroed());
        SendMessageW(TIP.get(), TTM_NEWTOOLRECTW, 0, (&raw const info) as LPARAM);
    }
}

unsafe fn create_tips(ui: Ui) {
    let controls = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES };
    InitCommonControlsEx(&controls);
    let style = WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX;
    let tip = CreateWindowExW(
        WS_EX_TOPMOST, TOOLTIPS_CLASSW, null(), style, 0, 0, 0, 0, ui.main, null_mut(), GetModuleHandleW(null()), null(),
    );
    TIP.set(tip);
    theme::style_tooltip(tip);
    let texts = BUTTONS.iter().map(|b| b.2).chain(["Alternar entre código e formatado (Ctrl+Shift+V)", "Sumário (Ctrl+Shift+O)"]);
    for (index, text) in texts.enumerate() {
        let mut text = wide(text);
        let mut info: TTTOOLINFOW = zeroed();
        info.cbSize = size_of::<TTTOOLINFOW>() as u32;
        info.uFlags = TTF_SUBCLASS;
        info.hwnd = ui.main;
        info.uId = index;
        info.lpszText = text.as_mut_ptr();
        // A dica copia o texto.
        SendMessageW(tip, TTM_ADDTOOLW, 0, (&raw const info) as LPARAM);
    }
}

/// O tema mudou.
pub unsafe fn restyle() {
    if !TIP.get().is_null() {
        theme::style_tooltip(TIP.get());
    }
}
