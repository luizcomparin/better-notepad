//! Barra do caminho, no topo da janela, acima das abas: o caminho do arquivo da aba ativa e um
//! botão para abrir a pasta dele no Explorer.

use super::{message, scale, tabs, theme, wide, Ui};
use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// O mouse está sobre o botão, e se ele foi apertado ali.
    static HOT: Cell<bool> = const { Cell::new(false) };
    static PRESSED: Cell<bool> = const { Cell::new(false) };
}

pub fn height(ui: Ui) -> i32 {
    scale(ui, 26)
}

/// Botão "Abrir pasta", na ponta direita.
unsafe fn button(ui: Ui) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let margin = scale(ui, 3);
    RECT { left: client.right - scale(ui, 116), top: margin, right: client.right - scale(ui, 6), bottom: height(ui) - margin }
}

unsafe fn redraw(ui: Ui) {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    InvalidateRect(ui.main, &RECT { bottom: height(ui), ..client }, 0);
}

pub unsafe fn paint(ui: Ui, dc: HDC) {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let bar = RECT { bottom: height(ui), ..client };
    let colors = theme::colors();
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, bar.right.max(1), bar.bottom);
    let old_bitmap = SelectObject(memory, bitmap);
    let old_font = SelectObject(memory, GetCurrentObject(dc, OBJ_FONT as u32));
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &bar, colors.bar);
    let text = |label: &str, mut rect: RECT, color: COLORREF, flags: u32| {
        SetTextColor(memory, color);
        DrawTextW(memory, wide(label).as_ptr(), -1, &mut rect, flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    };
    let path = tabs::with(|tab| tab.path.clone());
    let button = button(ui);
    let left = scale(ui, 10);
    match &path {
        Some(path) => {
            let room = RECT { left, right: button.left - scale(ui, 8), ..bar };
            text(&path.display().to_string(), room, colors.bar_text, DT_LEFT | DT_PATH_ELLIPSIS);
            if HOT.get() || PRESSED.get() {
                SetDCBrushColor(memory, colors.line);
                let old_pen = SelectObject(memory, GetStockObject(NULL_PEN));
                let old_brush = SelectObject(memory, GetStockObject(DC_BRUSH));
                let radius = scale(ui, 6);
                RoundRect(memory, button.left, button.top, button.right, button.bottom, radius, radius);
                SelectObject(memory, old_brush);
                SelectObject(memory, old_pen);
            }
            // Ícone de pasta, da fonte de símbolos do Windows.
            let icons = CreateFontW(
                -scale(ui, 13), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0,
                CLEARTYPE_QUALITY as u32, 0, w!("Segoe MDL2 Assets"),
            );
            let icon_end = button.left + scale(ui, 30);
            let old = SelectObject(memory, icons);
            text("\u{E8B7}", RECT { right: icon_end, ..button }, colors.bar_text, DT_CENTER);
            SelectObject(memory, old);
            DeleteObject(icons);
            text("Abrir pasta", RECT { left: icon_end, ..button }, colors.bar_text, DT_LEFT);
        }
        None => text("Arquivo ainda não salvo", RECT { left, ..bar }, colors.disabled, DT_LEFT),
    }
    BitBlt(dc, 0, 0, bar.right, bar.bottom, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(bitmap);
    DeleteDC(memory);
}

/// Mouse sobre a barra. Devolve `false` se a mensagem não é dela.
pub unsafe fn mouse(ui: Ui, msg: u32, lparam: LPARAM) -> bool {
    let point = POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 };
    let inside = (0..height(ui)).contains(&point.y);
    // A barra de abas pode estar arrastando algo.
    if !PRESSED.get() && (!inside || GetCapture() == ui.main) {
        if msg == WM_MOUSEMOVE && HOT.replace(false) {
            redraw(ui);
        }
        return false;
    }
    let on_button = tabs::with(|tab| tab.path.is_some()) && PtInRect(&button(ui), point) != 0;
    match msg {
        WM_MOUSEMOVE => {
            if HOT.replace(on_button) != on_button {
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
        WM_LBUTTONDOWN if on_button => {
            PRESSED.set(true);
            SetCapture(ui.main);
            redraw(ui);
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.replace(false);
            ReleaseCapture();
            redraw(ui);
            if pressed && on_button {
                open_folder(ui);
            }
        }
        _ => {}
    }
    true
}

/// O mouse saiu da janela.
pub unsafe fn mouse_left(ui: Ui) {
    if HOT.replace(false) {
        redraw(ui);
    }
}

/// Abre no Explorer a pasta do arquivo da aba ativa, com ele selecionado. Se o arquivo ainda não
/// existe (caminho novo ou excluído), abre só a pasta.
pub unsafe fn open_folder(ui: Ui) {
    let Some(path) = tabs::with(|tab| tab.path.clone()) else {
        return;
    };
    let folder = path.parent().filter(|p| p.is_dir());
    if path.is_file() {
        let args = wide(&format!("/select,\"{}\"", path.display()));
        ShellExecuteW(ui.main, w!("open"), w!("explorer.exe"), args.as_ptr(), null(), SW_SHOWNORMAL);
    } else if let Some(folder) = folder {
        ShellExecuteW(ui.main, w!("open"), wide(&folder.display().to_string()).as_ptr(), null(), null(), SW_SHOWNORMAL);
    } else {
        let folder = path.parent().unwrap_or(Path::new(""));
        message(ui.main, &format!("A pasta {} não existe mais.", folder.display()), MB_ICONINFORMATION);
    }
}
