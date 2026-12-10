//! Barra do caminho, no topo da janela, acima das abas: o botão que mostra ou esconde a barra
//! lateral, o caminho do arquivo da aba ativa e um botão para abrir a pasta dele no Explorer.

use super::{message, scale, sidebar, tabs, theme, wide, Ui};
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

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Sidebar,
    Folder,
}

thread_local! {
    /// Botão sob o mouse, e o que foi apertado.
    static HOT: Cell<Option<Button>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Button>> = const { Cell::new(None) };
}

pub fn height(ui: Ui) -> i32 {
    scale(ui, 26)
}

/// "Abrir pasta", na ponta direita, e o da barra lateral, na esquerda.
unsafe fn button(ui: Ui, which: Button) -> RECT {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let margin = scale(ui, 3);
    let (left, right) = match which {
        Button::Sidebar => (scale(ui, 4), scale(ui, 34)),
        Button::Folder => (client.right - scale(ui, 116), client.right - scale(ui, 6)),
    };
    RECT { left, top: margin, right, bottom: height(ui) - margin }
}

/// Botão sob o ponto. O de abrir a pasta só existe quando a aba tem arquivo.
unsafe fn button_at(ui: Ui, point: POINT) -> Option<Button> {
    let has_path = tabs::with(|tab| tab.path.is_some());
    [Button::Sidebar, Button::Folder]
        .into_iter()
        .filter(|&b| b == Button::Sidebar || has_path)
        .find(|&b| PtInRect(&button(ui, b), point) != 0)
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
    let highlight = |which: Button| {
        if HOT.get() == Some(which) || PRESSED.get() == Some(which) {
            let rect = button(ui, which);
            SetDCBrushColor(memory, colors.line);
            let old_pen = SelectObject(memory, GetStockObject(NULL_PEN));
            let old_brush = SelectObject(memory, GetStockObject(DC_BRUSH));
            let radius = scale(ui, 6);
            RoundRect(memory, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
            SelectObject(memory, old_brush);
            SelectObject(memory, old_pen);
        }
    };
    // Ícones da fonte de símbolos do Windows.
    let icons = CreateFontW(
        -scale(ui, 13), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0,
        CLEARTYPE_QUALITY as u32, 0, w!("Segoe MDL2 Assets"),
    );
    let icon = |glyph: &str, rect: RECT| {
        let old = SelectObject(memory, icons);
        text(glyph, rect, colors.bar_text, DT_CENTER);
        SelectObject(memory, old);
    };
    let toggle = button(ui, Button::Sidebar);
    highlight(Button::Sidebar);
    icon("\u{E700}", toggle);

    let path = tabs::with(|tab| tab.path.clone());
    let folder = button(ui, Button::Folder);
    let left = toggle.right + scale(ui, 6);
    match &path {
        Some(path) => {
            let room = RECT { left, right: folder.left - scale(ui, 8), ..bar };
            text(&path.display().to_string(), room, colors.bar_text, DT_LEFT | DT_PATH_ELLIPSIS);
            highlight(Button::Folder);
            let icon_end = folder.left + scale(ui, 30);
            icon("\u{E8B7}", RECT { right: icon_end, ..folder });
            text("Abrir pasta", RECT { left: icon_end, ..folder }, colors.bar_text, DT_LEFT);
        }
        None => text("Arquivo ainda não salvo", RECT { left, ..bar }, colors.disabled, DT_LEFT),
    }
    DeleteObject(icons);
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
    if PRESSED.get().is_none() && (!inside || GetCapture() == ui.main) {
        if msg == WM_MOUSEMOVE && HOT.replace(None).is_some() {
            redraw(ui);
        }
        return false;
    }
    let under = button_at(ui, point);
    match msg {
        WM_MOUSEMOVE => {
            if HOT.replace(under) != under {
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
        WM_LBUTTONDOWN if under.is_some() => {
            PRESSED.set(under);
            SetCapture(ui.main);
            redraw(ui);
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.replace(None);
            ReleaseCapture();
            redraw(ui);
            match pressed.filter(|&p| Some(p) == under) {
                Some(Button::Sidebar) => sidebar::toggle(ui),
                Some(Button::Folder) => open_folder(ui),
                _ => {}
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

/// Abre no Explorer a pasta do arquivo da aba ativa, com ele selecionado. Se o arquivo ainda não
/// existe (caminho novo ou excluído), abre só a pasta.
pub unsafe fn open_folder(ui: Ui) {
    if let Some(path) = tabs::with(|tab| tab.path.clone()) {
        show_in_folder(ui, &path);
    }
}

/// Abre no Explorer a pasta do arquivo, com ele selecionado, ou só a pasta.
pub unsafe fn show_in_folder(ui: Ui, path: &Path) {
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
