//! Visão formatada dos arquivos Markdown: um RichEdit só de leitura, um por janela,
//! criado na primeira vez que alguém o usa (assim a abertura do app não paga por ele).

use super::{drop, editor, outline, scale, send, theme, Ui, ZOOM};
use crate::markdown;
use std::cell::Cell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows_sys::Win32::UI::Controls::{EM_GETLINECOUNT, EM_GETRECT, EM_LINESCROLL, EM_SETRECT, NMHDR};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// De richedit.h, que o windows-sys não traz.
const EM_SETEVENTMASK: u32 = WM_USER + 69;
const EM_GETTEXTRANGE: u32 = WM_USER + 75;
const EM_AUTOURLDETECT: u32 = WM_USER + 91;
const EM_SETTEXTEX: u32 = WM_USER + 97;
const EM_SETTYPOGRAPHYOPTIONS: u32 = WM_USER + 202;
const EM_GETSCROLLPOS: u32 = WM_USER + 221;
const EM_SETSCROLLPOS: u32 = WM_USER + 222;
const EM_SETZOOM: u32 = WM_USER + 225;
const TO_ADVANCEDTYPOGRAPHY: usize = 1;
/// Redesenho depois que a janela para de mudar de tamanho (os outros timers estão em win.rs).
pub const RENDER_TIMER: usize = 5;
/// Largura máxima do texto, como numa página: linhas longas demais cansam a leitura.
const MAX_WIDTH: i32 = 860;
pub const EN_LINK: u32 = 0x070B;
const ENM_LINK: isize = 0x0400_0000;
const ENM_SCROLL: isize = 0x0000_0004;
/// Aviso de rolagem (pela barra ou pela roda), num WM_COMMAND.
pub const EN_VSCROLL: u16 = 0x0602;
const EM_POSFROMCHAR: u32 = 0x00D6;
const EM_CHARFROMPOS: u32 = 0x00D7;

#[repr(C)]
#[derive(Clone, Copy)]
struct CharRange {
    min: i32,
    max: i32,
}

#[repr(C)]
struct TextRange {
    chrg: CharRange,
    text: *mut u16,
}

/// richedit.h empacota as estruturas em 4 bytes, também em 64 bits.
#[repr(C, packed(4))]
struct EnLink {
    header: NMHDR,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    chrg: CharRange,
}

#[repr(C)]
struct SetText {
    flags: u32,
    codepage: u32,
}

thread_local! {
    static PREVIEW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// Largura útil do último desenho, em twips; tabelas e blocos de código dependem dela.
    static WIDTH: Cell<i32> = const { Cell::new(0) };
}

/// A janela da visão formatada; nula enquanto ninguém a usou.
pub fn window() -> HWND {
    PREVIEW.get()
}

pub unsafe fn is_shown() -> bool {
    !PREVIEW.get().is_null() && IsWindowVisible(PREVIEW.get()) != 0
}

/// Mostra a aba ativa formatada, começando em `fraction` (0 a 1) do texto.
pub unsafe fn show(ui: Ui, fraction: f32) {
    if PREVIEW.get().is_null() {
        let hwnd = create(ui.main);
        drop::install(ui.main, hwnd, false);
        PREVIEW.set(hwnd);
        restyle(ui);
    }
    let hwnd = PREVIEW.get();
    // Posiciona ainda escondida, para desenhar uma vez só e já na largura certa.
    super::layout(ui);
    render(ui);
    let lines = send(hwnd, EM_GETLINECOUNT, 0, 0);
    send(hwnd, EM_LINESCROLL, 0, (fraction.clamp(0.0, 1.0) * lines as f32) as isize);
    ShowWindow(hwnd, SW_SHOW);
}

pub unsafe fn hide() {
    if is_shown() {
        ShowWindow(PREVIEW.get(), SW_HIDE);
    }
}

/// Converte de novo o texto da aba ativa, sem sair do lugar.
pub unsafe fn render(ui: Ui) {
    let hwnd = PREVIEW.get();
    if hwnd.is_null() {
        return;
    }
    KillTimer(ui.main, RENDER_TIMER);
    let rtf = markdown::to_rtf(&editor::get_text(ui.edit()), &theme::markdown_palette(), WIDTH.get());
    let mut scroll: POINT = zeroed();
    send(hwnd, EM_GETSCROLLPOS, 0, (&raw mut scroll) as LPARAM);
    send(hwnd, WM_SETREDRAW, 0, 0);
    set_rtf(hwnd, &rtf);
    send(hwnd, EM_SETSCROLLPOS, 0, (&raw const scroll) as LPARAM);
    send(hwnd, WM_SETREDRAW, 1, 0);
    InvalidateRect(hwnd, null(), 1);
    outline::preview_changed();
}

/// Os parágrafos do texto formatado: posição do começo (em caracteres) e texto.
pub unsafe fn paragraphs() -> Vec<(i32, String)> {
    let hwnd = PREVIEW.get();
    if hwnd.is_null() {
        return Vec::new();
    }
    let text = text_range(hwnd, CharRange { min: 0, max: -1 });
    let mut list = Vec::new();
    let mut at = 0;
    for paragraph in text.split('\r') {
        list.push((at, paragraph.to_owned()));
        at += paragraph.encode_utf16().count() as i32 + 1;
    }
    list
}

/// Primeiro caractere à mostra no topo.
/// Caractere um pouco abaixo do topo do texto (`below` pixels): o título que acabou de chegar ao
/// topo, com o espaço antes dele, já conta.
pub unsafe fn char_near_top(below: i32) -> i32 {
    let hwnd = PREVIEW.get();
    let mut text: RECT = zeroed();
    send(hwnd, EM_GETRECT, 0, (&raw mut text) as LPARAM);
    let point = POINT { x: text.left + 1, y: text.top + below };
    send(hwnd, EM_CHARFROMPOS, 0, (&raw const point) as LPARAM) as i32
}

/// Posição vertical da rolagem, em pixels.
pub unsafe fn scroll_y() -> i32 {
    let mut scroll: POINT = zeroed();
    send(PREVIEW.get(), EM_GETSCROLLPOS, 0, (&raw mut scroll) as LPARAM);
    scroll.y
}

/// Rola até o caractere `at` ficar no topo.
pub unsafe fn scroll_to_char(ui: Ui, at: i32) {
    let hwnd = PREVIEW.get();
    let mut point: POINT = zeroed();
    send(hwnd, EM_POSFROMCHAR, (&raw mut point) as WPARAM, at as LPARAM);
    let mut scroll: POINT = zeroed();
    send(hwnd, EM_GETSCROLLPOS, 0, (&raw mut scroll) as LPARAM);
    // Um respiro acima do título, que tem espaço antes dele.
    scroll.y = (scroll.y + point.y - scale(ui, 16) - scale(ui, 8)).max(0);
    send(hwnd, EM_SETSCROLLPOS, 0, (&raw const scroll) as LPARAM);
}

/// Rola até a proporção `fraction` (0 a 1) do texto.
pub unsafe fn scroll_to_fraction(fraction: f32) {
    let hwnd = PREVIEW.get();
    let start = POINT { x: 0, y: 0 };
    send(hwnd, EM_SETSCROLLPOS, 0, (&raw const start) as LPARAM);
    let lines = send(hwnd, EM_GETLINECOUNT, 0, 0);
    send(hwnd, EM_LINESCROLL, 0, (fraction.clamp(0.0, 1.0) * lines as f32) as isize);
}

/// Põe a visão no lugar do editor. O texto fica numa coluna centralizada de largura limitada.
pub unsafe fn place(ui: Ui, rect: RECT) {
    let hwnd = PREVIEW.get();
    if hwnd.is_null() {
        return;
    }
    MoveWindow(hwnd, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, 1);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let (dpi, zoom) = (GetDpiForWindow(ui.main).max(1) as i32, ZOOM.get().max(10));
    let limit = MAX_WIDTH * dpi / 96 * zoom / 100;
    let width = (client.right - 2 * scale(ui, 28)).min(limit).max(1);
    let left = (client.right - width) / 2;
    let text = RECT { left, top: scale(ui, 16), right: left + width, bottom: client.bottom };
    send(hwnd, EM_SETRECT, 0, (&raw const text) as LPARAM);
    let twips = width * 1440 / dpi * 100 / zoom;
    // Um arquivo grande leva segundos para converter: espera a janela parar de mudar.
    if WIDTH.replace(twips) != twips && is_shown() {
        SetTimer(ui.main, RENDER_TIMER, 150, None);
    }
}

/// Tema ou zoom mudaram.
pub unsafe fn restyle(ui: Ui) {
    let hwnd = PREVIEW.get();
    if hwnd.is_null() {
        return;
    }
    theme::style_preview(hwnd);
    send(hwnd, EM_SETZOOM, ZOOM.get().max(10) as usize, 100);
    if is_shown() {
        super::layout(ui);
        render(ui);
    }
}

unsafe fn create(parent: HWND) -> HWND {
    LoadLibraryW(w!("msftedit.dll"));
    let style = WS_CHILD | WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32;
    let hwnd = CreateWindowExW(0, w!("RICHEDIT50W"), null(), style, 0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null());
    send(hwnd, EM_SETEVENTMASK, 0, ENM_LINK | ENM_SCROLL);
    send(hwnd, EM_AUTOURLDETECT, 1, 0);
    send(hwnd, EM_SETTYPOGRAPHYOPTIONS, TO_ADVANCEDTYPOGRAPHY, TO_ADVANCEDTYPOGRAPHY as isize);
    hwnd
}

unsafe fn set_rtf(hwnd: HWND, rtf: &str) {
    let mut bytes = rtf.as_bytes().to_vec();
    bytes.push(0);
    let options = SetText { flags: 0, codepage: 0 };
    send(hwnd, EM_SETTEXTEX, (&raw const options) as WPARAM, bytes.as_ptr() as LPARAM);
}

unsafe fn text_range(hwnd: HWND, mut range: CharRange) -> String {
    if range.max < 0 {
        range.max = GetWindowTextLengthW(hwnd);
    }
    let mut buffer = vec![0u16; (range.max - range.min).max(0) as usize + 1];
    let mut request = TextRange { chrg: range, text: buffer.as_mut_ptr() };
    let len = send(hwnd, EM_GETTEXTRANGE, 0, (&raw mut request) as LPARAM);
    String::from_utf16_lossy(&buffer[..(len.max(0) as usize).min(buffer.len() - 1)])
}

/// Endereço do link clicado, ou `None` se a notificação não é um clique em link.
pub unsafe fn clicked_link(hwnd: HWND, lparam: LPARAM) -> Option<String> {
    let link = &*(lparam as *const EnLink);
    if link.header.code != EN_LINK || link.msg != WM_LBUTTONUP {
        return None;
    }
    let text = text_range(hwnd, link.chrg);
    // Link com nome: o endereço vem num trecho oculto antes do nome, `HYPERLINK "endereço"nome`.
    // Sem ele, é um endereço escrito direto no texto, achado pelo próprio RichEdit.
    match text.find("HYPERLINK \"") {
        Some(start) => {
            let url = &text[start + "HYPERLINK \"".len()..];
            Some(url[..url.find('"')?].to_owned())
        }
        None => Some(text.trim().to_owned()).filter(|url| !url.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{to_rtf, Palette};

    thread_local! {
        static CLICKED: Cell<Option<String>> = const { Cell::new(None) };
    }

    unsafe extern "system" fn parent_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_NOTIFY {
            let header = &*(lparam as *const NMHDR);
            if let Some(url) = clicked_link(header.hwndFrom, lparam) {
                CLICKED.set(Some(url));
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    #[test]
    fn clicks_find_the_address() {
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(parent_proc), lpszClassName: w!("PreviewTestParent"), ..zeroed() };
            RegisterClassW(&class);
            let style = WS_OVERLAPPEDWINDOW;
            let parent = CreateWindowExW(0, class.lpszClassName, null(), style, 0, 0, 700, 400, null_mut(), null_mut(), null_mut(), null());
            let preview = create(parent);
            MoveWindow(preview, 0, 0, 700, 400, 0);
            ShowWindow(preview, SW_SHOW);
            let palette = Palette { text: 0, dim: 0x808080, link: 0xFF0000, code_back: 0xEEEEEE, border: 0xCCCCCC, background: 0xFFFFFF };
            let md = "Veja [o site](https://exemplo.com/a?b=1) e [outro](docs/b%20c.md), ou https://direto.org/x hoje.";
            set_rtf(preview, &to_rtf(md, &palette, 8000));
            let all = text_range(preview, CharRange { min: 0, max: -1 });
            for (label, expected) in [("o site", "https://exemplo.com/a?b=1"), ("outro", "docs/b%20c.md"), ("direto", "https://direto.org/x")] {
                let at = all.find(label).unwrap() as i32 + 2;
                let mut point: POINT = zeroed();
                const EM_POSFROMCHAR: u32 = 0x00D6;
                send(preview, EM_POSFROMCHAR, (&raw mut point) as WPARAM, at as LPARAM);
                let lparam = (point.x + 2) as isize | ((point.y + 5) as isize) << 16;
                send(preview, WM_LBUTTONDOWN, 1, lparam);
                send(preview, WM_LBUTTONUP, 0, lparam);
                assert_eq!(CLICKED.take().as_deref(), Some(expected), "{label}");
            }
            DestroyWindow(parent);
        }
    }
}

