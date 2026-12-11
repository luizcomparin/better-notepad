//! Sumário, à direita do editor: os títulos do arquivo (`#`, `##`...), recuados pelo nível, para
//! navegar entre as seções, como no Notion. Vale para qualquer arquivo. Pode ser escondido e ter a
//! largura ajustada arrastando a borda esquerda, como a barra lateral.

use super::{editor, layout, preview, scale, send, status_font, tabs, theme, Ui, UI};
use crate::outline::{self, Heading};
use crate::scintilla::*;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: *const u16 = w!("BetterNotepadOutline");
/// Largura padrão e limites, em pixels a 96 dpi.
const DEFAULT_WIDTH: i32 = 240;
const MIN_WIDTH: i32 = 140;
const MAX_WIDTH: i32 = 600;
/// Relê os títulos depois que o texto para de mudar (os outros timers estão em win.rs).
pub const READ_TIMER: usize = 7;
/// Acompanha a rolagem da visão formatada depois que ela para.
pub const FOLLOW_TIMER: usize = 8;

/// Parte do sumário sob o mouse.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    /// Índice em `HEADINGS`.
    Row(usize),
    /// Borda esquerda, que muda a largura.
    Edge,
    /// Barra de rolagem, na direita.
    Bar,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Em pixels a 96 dpi.
    static WIDTH: Cell<i32> = const { Cell::new(DEFAULT_WIDTH) };
    static HEADINGS: RefCell<Vec<Heading>> = const { RefCell::new(Vec::new()) };
    /// Editor e tipo (Markdown ou não) da última leitura: outra aba, ou outro tipo, relê na hora.
    static READ_FROM: Cell<(HWND, bool)> = const { Cell::new((null_mut(), false)) };
    /// Onde cada título aparece na visão formatada; `None` até alguém precisar.
    static IN_PREVIEW: RefCell<Option<Vec<Option<i32>>>> = const { RefCell::new(None) };
    /// Seção em que o texto à mostra está.
    static CURRENT: Cell<Option<usize>> = const { Cell::new(None) };
    /// Título clicado com a visão formatada à mostra e a rolagem dela depois do clique. Enquanto a
    /// rolagem não muda, ele continua marcado, mesmo que o texto não tenha rolado até ele (no fim
    /// do arquivo, por exemplo).
    static CLICKED: Cell<Option<(usize, i32)>> = const { Cell::new(None) };
    static HOT: Cell<Option<Spot>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Spot>> = const { Cell::new(None) };
    /// Arrastando a borda: x do mouse na tela e largura no início.
    static RESIZING: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static SCROLL: Cell<i32> = const { Cell::new(0) };
    /// Arrastando o marcador da barra de rolagem: y do mouse e rolagem no início.
    static DRAGGING: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static TIP: Cell<HWND> = const { Cell::new(null_mut()) };
}

// ---------- Estado lembrado ----------

pub fn is_shown() -> bool {
    SHOWN.get()
}

/// Configurações guardadas no banco: visível e largura.
pub fn settings() -> (bool, i32) {
    (SHOWN.get(), WIDTH.get())
}

pub fn load_settings(shown: Option<bool>, width: Option<i32>) {
    SHOWN.set(shown.unwrap_or(false));
    WIDTH.set(width.unwrap_or(DEFAULT_WIDTH).clamp(MIN_WIDTH, MAX_WIDTH));
}

pub unsafe fn toggle(ui: Ui) {
    SHOWN.set(!SHOWN.get());
    if SHOWN.get() {
        read(ui);
    }
    layout(ui);
    // O botão da barra de formatação fica marcado enquanto o sumário aparece.
    InvalidateRect(ui.main, null(), 0);
}

// ---------- Títulos ----------

/// Relê os títulos da aba ativa, se o sumário está à mostra.
unsafe fn read(ui: Ui) {
    KillTimer(ui.main, READ_TIMER);
    if !SHOWN.get() {
        return;
    }
    let edit = ui.edit();
    let markdown = tabs::active_is_markdown();
    READ_FROM.set((edit, markdown));
    let list = editor::with_bytes(edit, |text| outline::headings(text, markdown));    HEADINGS.set(list);
    IN_PREVIEW.set(None);
    CURRENT.set(None);
    CLICKED.set(None);
    scroll_by(ui, 0);
    follow(ui);
    refresh();
}

/// O texto mudou: relê os títulos daqui a pouco, para não reler a cada tecla.
pub unsafe fn text_changed(ui: Ui) {
    if SHOWN.get() {
        SetTimer(ui.main, READ_TIMER, 300, None);
    }
}

pub unsafe fn timer(ui: Ui, id: usize) {
    if id == READ_TIMER {
        read(ui);
    } else {
        KillTimer(ui.main, FOLLOW_TIMER);
        follow(ui);
    }
}

/// Outra aba ou outro arquivo (chamado com o título da janela): relê na hora se mudou o editor ou
/// o tipo; senão, só acompanha a posição.
pub unsafe fn tab_changed(ui: Ui) {
    if !SHOWN.get() {
        return;
    }
    if READ_FROM.get() != (ui.edit(), tabs::active_is_markdown()) {
        read(ui);
    } else {
        follow(ui);
    }
}

/// A visão formatada foi refeita: as posições dos títulos nela mudaram.
pub fn preview_changed() {
    IN_PREVIEW.set(None);
}

/// A visão formatada rolou: acompanha quando ela parar.
pub unsafe fn preview_scrolled(ui: Ui) {
    if SHOWN.get() {
        SetTimer(ui.main, FOLLOW_TIMER, 120, None);
    }
}

/// Posições dos títulos na visão formatada.
unsafe fn in_preview() -> Vec<Option<i32>> {
    if let Some(list) = IN_PREVIEW.with_borrow(Clone::clone) {
        return list;
    }
    let paragraphs = preview::paragraphs();
    let list = HEADINGS.with_borrow(|headings| outline::locate(headings, paragraphs.iter().map(|(at, text)| (*at, text.as_str()))));
    IN_PREVIEW.set(Some(list.clone()));
    list
}

/// Marca a seção à mostra: no editor, a do cursor, se ele está à vista, ou a do topo; na visão
/// formatada, a do topo.
pub unsafe fn follow(ui: Ui) {
    if !SHOWN.get() {
        return;
    }
    let current = if preview::is_shown() {
        match CLICKED.get() {
            Some((index, scroll)) if scroll == preview::scroll_y() => Some(index),
            _ => {
                CLICKED.set(None);
                let top = preview::char_near_top(scale(ui, 40));
                in_preview().iter().rposition(|at| at.is_some_and(|at| at <= top))
            }
        }
    } else {
        let edit = ui.edit();
        let first = send(edit, SCI_GETFIRSTVISIBLELINE, 0, 0);
        let on_screen = send(edit, SCI_LINESONSCREEN, 0, 0);
        let caret = editor::caret_position(edit).0 - 1;
        let shown = send(edit, SCI_VISIBLEFROMDOCLINE, caret, 0);
        let line = if shown >= first && shown < first + on_screen.max(1) {
            caret
        } else {
            send(edit, SCI_DOCLINEFROMVISIBLE, first as usize, 0) as usize
        };
        HEADINGS.with_borrow(|headings| outline::section_at(headings, line))
    };
    if CURRENT.replace(current) != current {
        if let Some(index) = current {
            reveal(ui, index);
        }
        refresh();
    }
}

/// Vai para o título: no editor, põe o cursor nele e o leva ao topo; na visão formatada, rola até
/// ele.
unsafe fn go(ui: Ui, index: usize) {
    let Some(line) = HEADINGS.with_borrow(|headings| headings.get(index).map(|h| h.line)) else {
        return;
    };
    if preview::is_shown() {
        match in_preview().get(index).copied().flatten() {
            Some(at) => preview::scroll_to_char(ui, at),
            // Não achado (um título com link, por exemplo): a mesma proporção do texto.
            None => preview::scroll_to_fraction(line as f32 / editor::line_count(ui.edit()).max(1) as f32),
        }
        CLICKED.set(Some((index, preview::scroll_y())));
    } else {
        let edit = ui.edit();
        editor::go_to_line(edit, line + 1);
        let shown = send(edit, SCI_VISIBLEFROMDOCLINE, line, 0);
        send(edit, SCI_SETFIRSTVISIBLELINE, shown as usize, 0);
    }
    CURRENT.set(Some(index));
    refresh();
    SetFocus(ui.view());
}

// ---------- Janela ----------

fn refresh() {
    let window = WINDOW.get();
    if !window.is_null() {
        unsafe { InvalidateRect(window, null(), 0) };
    }
}

/// Posiciona o sumário na direita, entre `top` e `bottom`, e devolve a largura ocupada (0 se
/// escondido). `left` é onde o editor começa: ele nunca fica com menos da metade do que sobra.
pub unsafe fn place(ui: Ui, left: i32, top: i32, bottom: i32) -> i32 {
    if !SHOWN.get() {
        if !WINDOW.get().is_null() {
            ShowWindow(WINDOW.get(), SW_HIDE);
        }
        return 0;
    }
    if WINDOW.get().is_null() {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: CLASS,
            ..zeroed()
        };
        RegisterClassExW(&class);
        let style = WS_CHILD | WS_CLIPSIBLINGS;
        let window = CreateWindowExW(0, CLASS, null(), style, 0, 0, 0, 0, ui.main, null_mut(), GetModuleHandleW(null()), null());
        WINDOW.set(window);
    }
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let width = scale(ui, WIDTH.get()).min((client.right - left) / 2).max(0);
    let x = client.right - width;
    SetWindowPos(WINDOW.get(), null_mut(), x, top, width, (bottom - top).max(0), SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(WINDOW.get(), null(), 0);
    width
}

fn header_height(ui: Ui) -> i32 {
    scale(ui, 30)
}

fn row_height(ui: Ui) -> i32 {
    scale(ui, 26)
}

/// Linhas ocupadas: o aviso de nenhum título ocupa três.
fn lines() -> i32 {
    match HEADINGS.with_borrow(Vec::len) {
        0 => 3,
        n => n as i32,
    }
}

unsafe fn scroll_by(ui: Ui, delta: i32) {
    let window = WINDOW.get();
    if window.is_null() {
        return;
    }
    let mut client: RECT = zeroed();
    GetClientRect(window, &mut client);
    let limit = (content_height(ui) - (client.bottom - header_height(ui))).max(0);
    let scroll = (SCROLL.get() + delta).clamp(0, limit);
    if SCROLL.replace(scroll) != scroll {
        HOT.set(None);
        update_tip(ui);
        refresh();
    }
}

/// Altura das linhas, abaixo do título, com uma folga no fim.
fn content_height(ui: Ui) -> i32 {
    lines() * row_height(ui) + scale(ui, 8)
}

/// A barra de rolagem: o trilho, na direita e abaixo do título, e o marcador, cuja altura é a
/// proporção do que está à mostra. `None` quando tudo cabe.
unsafe fn scroll_bar(ui: Ui) -> Option<(RECT, RECT)> {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let header = header_height(ui);
    let (view, content) = (client.bottom - header, content_height(ui));
    if view <= 0 || content <= view {
        return None;
    }
    let track = RECT { left: client.right - scale(ui, 10), top: header, right: client.right, bottom: client.bottom };
    let height = (view * view / content).max(scale(ui, 24)).min(view);
    let top = header + (view - height) * SCROLL.get() / (content - view);
    Some((track, RECT { top, bottom: top + height, ..track }))
}

/// Rola o sumário, se preciso, para a linha `index` aparecer.
unsafe fn reveal(ui: Ui, index: usize) {
    let window = WINDOW.get();
    if window.is_null() {
        return;
    }
    let mut client: RECT = zeroed();
    GetClientRect(window, &mut client);
    let row = row_height(ui);
    let top = header_height(ui) + index as i32 * row - SCROLL.get();
    if top < header_height(ui) {
        scroll_by(ui, top - header_height(ui));
    } else if top + row > client.bottom {
        scroll_by(ui, top + row - client.bottom);
    }
}

/// Roda do mouse sobre o sumário (vai para o editor, que tem o foco; ver `sidebar::wheel`).
pub unsafe fn wheel(msg: &MSG) -> bool {
    let window = WINDOW.get();
    if msg.message != WM_MOUSEWHEEL || window.is_null() || IsWindowVisible(window) == 0 {
        return false;
    }
    let point = POINT { x: msg.lParam as i16 as i32, y: (msg.lParam >> 16) as i16 as i32 };
    let (Some(ui), true) = (UI.get(), WindowFromPoint(point) == window) else {
        return false;
    };
    let delta = (msg.wParam >> 16) as i16 as i32;
    scroll_by(ui, -delta * row_height(ui) * 3 / 120);
    true
}

unsafe fn spot_at(ui: Ui, x: i32, y: i32) -> Option<Spot> {
    if x < scale(ui, 5) {
        return Some(Spot::Edge);
    }
    if scroll_bar(ui).is_some_and(|(track, _)| x >= track.left && y >= track.top) {
        return Some(Spot::Bar);
    }
    let y = y + SCROLL.get() - header_height(ui);
    if y < 0 {
        return None;
    }
    let index = (y / row_height(ui)) as usize;
    (index < HEADINGS.with_borrow(Vec::len)).then_some(Spot::Row(index))
}

/// Recuo de cada nível, contado a partir do menor nível do arquivo.
fn indent(ui: Ui, headings: &[Heading], heading: &Heading) -> i32 {
    let least = headings.iter().map(|h| h.level).min().unwrap_or(1);
    i32::from(heading.level - least) * scale(ui, 14)
}

/// Dica com o título inteiro, que pode não caber.
unsafe fn update_tip(ui: Ui) {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let tip = match HOT.get() {
        Some(Spot::Row(index)) => HEADINGS.with_borrow(|headings| {
            let top = header_height(ui) + index as i32 * row_height(ui) - SCROLL.get();
            let rect = RECT { left: scale(ui, 5), top, right: client.right, bottom: top + row_height(ui) };
            headings.get(index).map(|h| (rect, format!("{} · linha {}", h.title, h.line + 1)))
        }),
        _ => None,
    };
    super::hover_tip(&TIP, WINDOW.get(), tip.as_ref().map(|(rect, text)| (*rect, text.as_str())));
}

/// O tema mudou.
pub unsafe fn restyle() {
    if !TIP.get().is_null() {
        theme::style_tooltip(TIP.get());
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = UI.get() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            paint(ui, hwnd, dc);
            EndPaint(hwnd, &ps);
        }
        WM_PRINTCLIENT => paint(ui, hwnd, wparam as HDC),
        WM_ERASEBKGND => return 1,
        WM_SIZE => scroll_by(ui, 0),
        WM_SETCURSOR if HOT.get() == Some(Spot::Edge) || RESIZING.get().is_some() => {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            return 1;
        }
        WM_MOUSEMOVE => {
            if let Some((from, width)) = RESIZING.get() {
                // Em coordenadas da tela: a janela anda junto com a borda.
                let mut point = POINT { x, y };
                ClientToScreen(hwnd, &mut point);
                let dpi = scale(ui, 1000).max(1);
                let width = (width + (from - point.x) * 1000 / dpi).clamp(MIN_WIDTH, MAX_WIDTH);
                if WIDTH.replace(width) != width {
                    layout(ui);
                    UpdateWindow(ui.main);
                }
                return 0;
            }
            if let Some((from, start)) = DRAGGING.get() {
                if let Some((track, thumb)) = scroll_bar(ui) {
                    let room = (track.bottom - track.top - (thumb.bottom - thumb.top)).max(1);
                    let limit = content_height(ui) - (track.bottom - track.top);
                    scroll_by(ui, start + (y - from) * limit / room - SCROLL.get());
                }
                return 0;
            }
            let spot = spot_at(ui, x, y);
            if HOT.replace(spot) != spot {
                let mut track =
                    TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut track);
                update_tip(ui);
                refresh();
            }
        }
        WM_MOUSELEAVE => {
            if HOT.replace(None).is_some() {
                update_tip(ui);
                refresh();
            }
        }
        WM_LBUTTONDOWN => {
            let spot = spot_at(ui, x, y);
            if spot == Some(Spot::Edge) {
                let mut point = POINT { x, y };
                ClientToScreen(hwnd, &mut point);
                RESIZING.set(Some((point.x, WIDTH.get())));
            }
            if let (Some(Spot::Bar), Some((track, thumb))) = (spot, scroll_bar(ui)) {
                if y >= thumb.top && y < thumb.bottom {
                    DRAGGING.set(Some((y, SCROLL.get())));
                } else {
                    // Clique no trilho: uma página para o lado do clique.
                    let page = track.bottom - track.top - row_height(ui);
                    scroll_by(ui, if y < thumb.top { -page } else { page });
                }
                refresh();
            }
            PRESSED.set(spot);
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.replace(None);
            let resized = RESIZING.replace(None).is_some();
            let dragged = DRAGGING.replace(None).is_some();
            ReleaseCapture();
            if resized || dragged {
                refresh();
                return 0;
            }
            if let (Some(Spot::Row(index)), true) = (pressed, pressed == spot_at(ui, x, y)) {
                go(ui, index);
            }
        }
        WM_CAPTURECHANGED => {
            PRESSED.set(None);
            RESIZING.set(None);
            if DRAGGING.replace(None).is_some() {
                refresh();
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

unsafe fn paint(ui: Ui, hwnd: HWND, dc: HDC) {
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let colors = theme::colors();
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, client.right.max(1), client.bottom.max(1));
    let old_bitmap = SelectObject(memory, bitmap);
    let font = status_font(ui);
    let old_font = SelectObject(memory, font);
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &client, colors.bar);
    let text = |label: &str, mut rect: RECT, color: COLORREF, flags: u32| {
        SetTextColor(memory, color);
        DrawTextW(memory, super::wide(label).as_ptr(), -1, &mut rect, flags | DT_NOPREFIX);
    };
    let line = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
    let padding = scale(ui, 10);
    let row = row_height(ui);
    let hot = HOT.get();
    let current = CURRENT.get();
    let bar = scroll_bar(ui);
    // Com a barra de rolagem, os números das linhas se afastam dela.
    let right = client.right - padding - if bar.is_some() { scale(ui, 6) } else { 0 };

    HEADINGS.with_borrow(|headings| {
        let mut top = header_height(ui) - SCROLL.get();
        if headings.is_empty() {
            let hint = RECT { left: padding + scale(ui, 4), top: top + scale(ui, 4), right: client.right - padding, bottom: top + 3 * row };
            let tip = "Nenhum título. As linhas que começam com #, ## ou ### viram seções aqui.";
            text(tip, hint, colors.disabled, DT_LEFT | DT_WORDBREAK);
        }
        for (index, heading) in headings.iter().enumerate() {
            let rect = RECT { left: scale(ui, 1), top, right: client.right, bottom: top + row };
            top += row;
            if rect.bottom < 0 || rect.top > client.bottom {
                continue;
            }
            let on = current == Some(index);
            if on {
                theme::fill(memory, &rect, colors.background);
            } else if hot == Some(Spot::Row(index)) {
                theme::fill(memory, &rect, colors.line);
            }
            let left = padding + scale(ui, 4) + indent(ui, headings, heading);
            // O número da linha, apagado, à direita; o título fica com o resto.
            let number = (heading.line + 1).to_string();
            let mut size: SIZE = zeroed();
            let units: Vec<u16> = number.encode_utf16().collect();
            GetTextExtentPoint32W(memory, units.as_ptr(), units.len() as i32, &mut size);
            let numbers = RECT { left: right - size.cx, right, ..rect };
            text(&number, numbers, colors.disabled, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            let room = RECT { left, right: numbers.left - scale(ui, 8), ..rect };
            text(&heading.title, room, if on { colors.text } else { colors.bar_text }, DT_LEFT | line);
        }
    });

    // O título fica parado no topo.
    let header = RECT { left: 0, top: 0, right: client.right, bottom: header_height(ui) };
    theme::fill(memory, &header, colors.bar);
    let count = HEADINGS.with_borrow(Vec::len);
    let title = if count > 0 { format!("SUMÁRIO ({count})") } else { "SUMÁRIO".to_owned() };
    text(&title, RECT { left: padding + scale(ui, 4), right: client.right - padding, ..header }, colors.bar_text, DT_LEFT | line);

    // Marcador da barra de rolagem: fino, e mais largo e claro sob o mouse ou arrastado.
    if let Some((track, thumb)) = bar {
        let active = DRAGGING.get().is_some() || hot == Some(Spot::Bar);
        let width = scale(ui, if active { 8 } else { 4 });
        let right = track.right - scale(ui, 2);
        let mark = RECT { left: right - width, top: thumb.top + scale(ui, 2), right, bottom: thumb.bottom - scale(ui, 2) };
        theme::fill(memory, &mark, if active { colors.bar_text } else { colors.disabled });
    }

    // Borda esquerda, que também é a alça para mudar a largura.
    let border = if hot == Some(Spot::Edge) || RESIZING.get().is_some() { colors.disabled } else { colors.line };
    theme::fill(memory, &RECT { right: 1, ..client }, border);

    BitBlt(dc, 0, 0, client.right, client.bottom, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(font);
    DeleteObject(bitmap);
    DeleteDC(memory);
}
