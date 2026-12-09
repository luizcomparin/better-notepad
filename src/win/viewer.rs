//! Visualizador de imagens dentro da janela, no lugar do editor (clique num selo), e a miniatura
//! que aparece ao parar o mouse sobre um selo.

use super::picture::Picture;
use super::{editor, image, message, scale, send, status_font, theme, wide, Ui, UI};
use crate::scintilla::*;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::SystemTime;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const VIEWER_CLASS: *const u16 = w!("BetterNotepadViewer");
const THUMBNAIL_CLASS: *const u16 = w!("BetterNotepadThumbnail");
/// Cada passo da roda multiplica a escala por isto.
const ZOOM_STEP: f64 = 1.25;

struct Showing {
    picture: Picture,
    label: String,
    /// Escala da imagem; `None` ajusta à janela (sem ampliar imagens pequenas).
    zoom: Option<f64>,
    /// Quanto o centro da imagem saiu do centro da área, em pixels.
    pan: (f64, f64),
    drag: Option<Drag>,
}

struct Drag {
    from: POINT,
    pan: (f64, f64),
    moved: bool,
}

/// Miniatura da última imagem sob o mouse.
struct Thumbnail {
    path: PathBuf,
    modified: Option<SystemTime>,
    /// Nulo quando a imagem não pôde ser lida; aí aparece `note`.
    bitmap: HBITMAP,
    size: (i32, i32),
    note: String,
}

thread_local! {
    static VIEWER: Cell<HWND> = const { Cell::new(null_mut()) };
    /// O que o visualizador cobre (editor ou visão formatada), para voltar ao fechar.
    static COVERED: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHOWING: RefCell<Option<Showing>> = const { RefCell::new(None) };
    static POPUP: Cell<HWND> = const { Cell::new(null_mut()) };
    static THUMBNAIL: RefCell<Option<Thumbnail>> = const { RefCell::new(None) };
}

unsafe fn register(class: *const u16, procedure: WNDPROC, style: WNDCLASS_STYLES) {
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style,
        lpfnWndProc: procedure,
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class,
        ..zeroed()
    };
    // Registrar de novo só falha, sem efeito.
    RegisterClassExW(&class);
}

pub unsafe fn is_shown() -> bool {
    !VIEWER.get().is_null() && IsWindowVisible(VIEWER.get()) != 0
}

pub fn window() -> HWND {
    VIEWER.get()
}

// ---------- Visualizador ----------

pub unsafe fn show(ui: Ui, path: &Path, title: &str) {
    hide_thumbnail();
    let picture = match Picture::open(path) {
        Ok(picture) => picture,
        Err(e) => {
            let reason = if path.exists() { e } else { "O arquivo não foi encontrado.".into() };
            message(ui.main, &format!("Não foi possível abrir a imagem {}.\n\n{reason}", path.display()), MB_ICONINFORMATION);
            return;
        }
    };
    let (width, height) = picture.size();
    let name = if title.trim().is_empty() { path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()) } else { title.trim().to_owned() };
    let label = format!("{name}   ·   {width} × {height}");
    SHOWING.set(Some(Showing { picture, label, zoom: None, pan: (0.0, 0.0), drag: None }));
    if VIEWER.get().is_null() {
        register(VIEWER_CLASS, Some(viewer_proc), CS_DBLCLKS);
        let style = WS_CHILD | WS_CLIPSIBLINGS;
        let hwnd = CreateWindowExW(0, VIEWER_CLASS, null(), style, 0, 0, 0, 0, ui.main, null_mut(), GetModuleHandleW(null()), null());
        VIEWER.set(hwnd);
    }
    let viewer = VIEWER.get();
    let covered = if is_shown() { COVERED.get() } else { ui.view() };
    COVERED.set(covered);
    let mut rect: RECT = zeroed();
    GetWindowRect(covered, &mut rect);
    MapWindowPoints(null_mut(), ui.main, (&raw mut rect).cast(), 2);
    SetWindowPos(viewer, HWND_TOP, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, SWP_SHOWWINDOW);
    ShowWindow(covered, SW_HIDE);
    InvalidateRect(viewer, null(), 0);
    SetFocus(viewer);
}

/// Fecha e volta a mostrar o que estava embaixo. Devolve se estava aberto.
pub unsafe fn close() -> bool {
    if !is_shown() {
        return false;
    }
    ShowWindow(VIEWER.get(), SW_HIDE);
    SHOWING.set(None);
    let covered = COVERED.replace(null_mut());
    if IsWindow(covered) != 0 {
        ShowWindow(covered, SW_SHOW);
        SetFocus(covered);
    }
    true
}

/// Mesmo lugar do editor.
pub unsafe fn place(rect: RECT) {
    if is_shown() {
        MoveWindow(VIEWER.get(), rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, 1);
    }
}

unsafe fn header_height(hwnd: HWND) -> i32 {
    34 * GetDpiForWindow(hwnd).max(96) as i32 / 96
}

/// Escala e retângulo da imagem dentro da janela.
fn geometry(client: RECT, header: i32, showing: &Showing) -> (f64, RECT) {
    let margin = 12.0;
    let (width, height) = showing.picture.size();
    let (width, height) = (width.max(1) as f64, height.max(1) as f64);
    let area_width = (client.right as f64 - 2.0 * margin).max(1.0);
    let area_height = (client.bottom as f64 - header as f64 - 2.0 * margin).max(1.0);
    let fit = (area_width / width).min(area_height / height).min(1.0);
    let zoom = showing.zoom.unwrap_or(fit);
    let center_x = client.right as f64 / 2.0 + showing.pan.0;
    let center_y = header as f64 + (client.bottom - header) as f64 / 2.0 + showing.pan.1;
    let (w, h) = (width * zoom, height * zoom);
    let rect = RECT {
        left: (center_x - w / 2.0).round() as i32,
        top: (center_y - h / 2.0).round() as i32,
        right: (center_x + w / 2.0).round() as i32,
        bottom: (center_y + h / 2.0).round() as i32,
    };
    (zoom, rect)
}

unsafe fn client(hwnd: HWND) -> RECT {
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    rect
}

unsafe fn paint_viewer(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut paint);
    let rect = client(hwnd);
    let header = header_height(hwnd);
    let colors = theme::colors();
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, rect.right.max(1), rect.bottom.max(1));
    let old_bitmap = SelectObject(memory, bitmap);
    theme::fill(memory, &rect, colors.background);
    let top = RECT { bottom: header, ..rect };
    theme::fill(memory, &top, colors.bar);
    theme::fill(memory, &RECT { top: header - 1, ..top }, colors.line);
    let label = SHOWING.with_borrow(|showing| {
        showing.as_ref().map(|showing| {
            let (zoom, image) = geometry(rect, header, showing);
            showing.picture.draw(memory, image);
            (showing.label.clone(), zoom)
        })
    });
    if let (Some((label, zoom)), Some(ui)) = (label, UI.get()) {
        let font = status_font(ui);
        let old_font = SelectObject(memory, font);
        SetBkMode(memory, TRANSPARENT as i32);
        SetTextColor(memory, colors.bar_text);
        let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        let side = scale(ui, 12);
        let hint = format!("{:.0}%   ·   roda: zoom   ·   Esc: fechar", zoom * 100.0);
        let mut right = RECT { left: side, right: top.right - side, ..top };
        DrawTextW(memory, wide(&hint).as_ptr(), -1, &mut right, flags | DT_RIGHT);
        let mut measure = right;
        DrawTextW(memory, wide(&hint).as_ptr(), -1, &mut measure, flags | DT_CALCRECT);
        let mut left = RECT { left: side, right: top.right - side - (measure.right - measure.left) - side, ..top };
        DrawTextW(memory, wide(&label).as_ptr(), -1, &mut left, flags | DT_LEFT | DT_END_ELLIPSIS);
        SelectObject(memory, old_font);
        DeleteObject(font);
    }
    BitBlt(dc, 0, 0, rect.right, rect.bottom, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_bitmap);
    DeleteObject(bitmap);
    DeleteDC(memory);
    EndPaint(hwnd, &paint);
}

/// Muda a escala mantendo parado o ponto da imagem sob `at` (coordenadas da janela).
unsafe fn zoom_at(hwnd: HWND, factor: Option<f64>, at: POINT) {
    let rect = client(hwnd);
    let header = header_height(hwnd);
    SHOWING.with_borrow_mut(|showing| {
        let Some(showing) = showing else {
            return;
        };
        let Some(factor) = factor else {
            showing.zoom = None;
            showing.pan = (0.0, 0.0);
            return;
        };
        let (zoom, image) = geometry(rect, header, showing);
        let new_zoom = (zoom * factor).clamp(0.02, 32.0);
        let center = ((image.left + image.right) as f64 / 2.0, (image.top + image.bottom) as f64 / 2.0);
        let ratio = new_zoom / zoom;
        let new_center = (at.x as f64 - (at.x as f64 - center.0) * ratio, at.y as f64 - (at.y as f64 - center.1) * ratio);
        showing.pan.0 += new_center.0 - center.0;
        showing.pan.1 += new_center.1 - center.1;
        showing.zoom = Some(new_zoom);
    });
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn point(lparam: LPARAM) -> POINT {
    POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 }
}

unsafe extern "system" fn viewer_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint_viewer(hwnd),
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
        }
        WM_MOUSEWHEEL => {
            let mut at = point(lparam);
            ScreenToClient(hwnd, &mut at);
            let steps = (wparam >> 16) as i16 as f64 / 120.0;
            zoom_at(hwnd, Some(ZOOM_STEP.powf(steps)), at);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let from = point(lparam);
            SHOWING.with_borrow_mut(|showing| {
                if let Some(showing) = showing {
                    showing.drag = Some(Drag { from, pan: showing.pan, moved: false });
                }
            });
        }
        WM_MOUSEMOVE => {
            let at = point(lparam);
            let moved = SHOWING.with_borrow_mut(|showing| {
                let drag = showing.as_mut().and_then(|s| s.drag.as_mut())?;
                let (dx, dy) = ((at.x - drag.from.x) as f64, (at.y - drag.from.y) as f64);
                drag.moved |= dx.abs() + dy.abs() > 3.0;
                Some((drag.pan.0 + dx, drag.pan.1 + dy, drag.moved))
            });
            if let Some((x, y, true)) = moved {
                SHOWING.with_borrow_mut(|showing| {
                    if let Some(showing) = showing {
                        showing.pan = (x, y);
                    }
                });
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let at = point(lparam);
            let (rect, header) = (client(hwnd), header_height(hwnd));
            // Um clique fora da imagem fecha; arrastar só move.
            let outside = SHOWING.with_borrow_mut(|showing| {
                let showing = showing.as_mut()?;
                let drag = showing.drag.take()?;
                let (_, image) = geometry(rect, header, showing);
                Some(!drag.moved && (at.y >= header) && PtInRect(&image, at) == 0)
            });
            if outside == Some(true) {
                close();
            }
        }
        WM_LBUTTONDBLCLK => {
            let fitted = SHOWING.with_borrow(|s| s.as_ref().is_some_and(|s| s.zoom.is_none()));
            if fitted {
                let current = SHOWING.with_borrow(|s| s.as_ref().map(|s| geometry(client(hwnd), header_height(hwnd), s).0));
                zoom_at(hwnd, current.map(|zoom| 1.0 / zoom), point(lparam));
            } else {
                zoom_at(hwnd, None, point(lparam));
            }
        }
        WM_KEYDOWN => {
            let rect = client(hwnd);
            let center = POINT { x: rect.right / 2, y: rect.bottom / 2 };
            match wparam as u16 {
                VK_ESCAPE => {
                    close();
                }
                VK_ADD | VK_OEM_PLUS => zoom_at(hwnd, Some(ZOOM_STEP), center),
                VK_SUBTRACT | VK_OEM_MINUS => zoom_at(hwnd, Some(1.0 / ZOOM_STEP), center),
                VK_NUMPAD0 => zoom_at(hwnd, None, center),
                key if key == b'0' as u16 => zoom_at(hwnd, None, center),
                _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_SETCURSOR if lparam as u16 == HTCLIENT as u16 => {
            let zoomed = SHOWING.with_borrow(|s| s.as_ref().is_some_and(|s| s.zoom.is_some()));
            SetCursor(LoadCursorW(null_mut(), if zoomed { IDC_SIZEALL } else { IDC_ARROW }));
            return 1;
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

// ---------- Miniatura ----------

/// SCN_DWELLSTART: o mouse parou sobre `position`. Sobre um selo, mostra a miniatura logo abaixo.
pub unsafe fn hover(ui: Ui, edit: HWND, position: isize) {
    if edit != ui.edit() || is_shown() || GetForegroundWindow() != ui.main {
        return;
    }
    let Some(badge) = editor::badge_at(edit, position) else {
        return;
    };
    let (size, padded) = thumbnail(ui, &image::resolve(&badge.target));
    if POPUP.get().is_null() {
        register(THUMBNAIL_CLASS, Some(thumbnail_proc), 0);
        let popup = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, THUMBNAIL_CLASS, null(), WS_POPUP | WS_BORDER,
            0, 0, 0, 0, ui.main, null_mut(), GetModuleHandleW(null()), null(),
        );
        POPUP.set(popup);
    }
    let start = badge.range.start as usize;
    let line = send(edit, SCI_LINEFROMPOSITION, start, 0) as usize;
    let mut at = POINT {
        x: send(edit, SCI_POINTXFROMPOSITION, 0, start as isize) as i32,
        y: send(edit, SCI_POINTYFROMPOSITION, 0, start as isize) as i32,
    };
    let line_height = send(edit, SCI_TEXTHEIGHT, line, 0) as i32;
    ClientToScreen(edit, &mut at);
    let (width, height) = (size.0 + 2 * padded + 2, size.1 + 2 * padded + 2);
    // Abaixo da linha; sem espaço na tela, acima dela.
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
    let work = info.rcWork;
    let gap = scale(ui, 4);
    let mut y = at.y + line_height + gap;
    if y + height > work.bottom {
        y = at.y - height - gap;
    }
    let x = at.x.min(work.right - width).max(work.left);
    SetWindowPos(POPUP.get(), HWND_TOP, x, y.max(work.top), width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(POPUP.get(), null(), 0);
}

pub unsafe fn hide_thumbnail() {
    if !POPUP.get().is_null() {
        ShowWindow(POPUP.get(), SW_HIDE);
    }
}

/// Prepara a miniatura de `path`, se ainda não está pronta. Devolve o tamanho do conteúdo e a margem.
unsafe fn thumbnail(ui: Ui, path: &Path) -> ((i32, i32), i32) {
    let padded = scale(ui, 4);
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let ready = THUMBNAIL.with_borrow(|t| t.as_ref().filter(|t| t.path == path && t.modified == modified).map(|t| t.size));
    if let Some(size) = ready {
        return (size, padded);
    }
    let limit = (scale(ui, 320), scale(ui, 240));
    let (bitmap, size, note) = match Picture::open(path) {
        Ok(picture) => {
            let (width, height) = picture.size();
            let fit = (limit.0 as f64 / width.max(1) as f64).min(limit.1 as f64 / height.max(1) as f64).min(1.0);
            let size = (((width as f64 * fit).round() as i32).max(1), ((height as f64 * fit).round() as i32).max(1));
            (render(&picture, size), size, String::new())
        }
        Err(e) => {
            let note = if path.exists() { format!("Não foi possível ler a imagem.\n{e}") } else { format!("Imagem não encontrada:\n{}", path.display()) };
            (null_mut(), measure(ui, &note), note)
        }
    };
    let new = Thumbnail { path: path.to_path_buf(), modified, bitmap, size, note };
    if let Some(old) = THUMBNAIL.replace(Some(new)) {
        if !old.bitmap.is_null() {
            DeleteObject(old.bitmap);
        }
    }
    (size, padded)
}

/// A imagem reduzida, sobre o fundo do tema (para as transparentes).
unsafe fn render(picture: &Picture, size: (i32, i32)) -> HBITMAP {
    let screen = GetDC(null_mut());
    let memory = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, size.0, size.1);
    let old = SelectObject(memory, bitmap);
    let rect = RECT { left: 0, top: 0, right: size.0, bottom: size.1 };
    theme::fill(memory, &rect, theme::colors().background);
    picture.draw(memory, rect);
    SelectObject(memory, old);
    DeleteDC(memory);
    ReleaseDC(null_mut(), screen);
    bitmap
}

unsafe fn measure(ui: Ui, text: &str) -> (i32, i32) {
    let screen = GetDC(null_mut());
    let font = status_font(ui);
    let old = SelectObject(screen, font);
    let mut rect = RECT { left: 0, top: 0, right: scale(ui, 360), bottom: 0 };
    DrawTextW(screen, wide(text).as_ptr(), -1, &mut rect, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
    SelectObject(screen, old);
    DeleteObject(font);
    ReleaseDC(null_mut(), screen);
    (rect.right + scale(ui, 8), rect.bottom + scale(ui, 4))
}

unsafe extern "system" fn thumbnail_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            let rect = client(hwnd);
            let colors = theme::colors();
            theme::fill(dc, &rect, colors.background);
            let (bitmap, size, note) = THUMBNAIL.with_borrow(|t| t.as_ref().map_or((null_mut(), (0, 0), String::new()), |t| (t.bitmap, t.size, t.note.clone())));
            let pad = (rect.right - size.0) / 2;
            if !bitmap.is_null() {
                let memory = CreateCompatibleDC(dc);
                let old = SelectObject(memory, bitmap);
                BitBlt(dc, pad, (rect.bottom - size.1) / 2, size.0, size.1, memory, 0, 0, SRCCOPY);
                SelectObject(memory, old);
                DeleteDC(memory);
            } else if let Some(ui) = UI.get() {
                let font = status_font(ui);
                let old = SelectObject(dc, font);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, colors.text);
                let mut text = RECT { left: pad + scale(ui, 4), top: pad, right: rect.right - pad, bottom: rect.bottom - pad };
                DrawTextW(dc, wide(&note).as_ptr(), -1, &mut text, DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(dc, old);
                DeleteObject(font);
            }
            EndPaint(hwnd, &paint);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
