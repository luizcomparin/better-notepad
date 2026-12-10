//! Barra lateral, à esquerda do editor: por enquanto só a seção "Favoritos", com os arquivos
//! marcados como favoritos (botão direito numa aba). Pode ser escondida e ter a largura ajustada
//! arrastando a borda direita.

use super::{layout, message, pathbar, scale, session, status_font, tabs, theme, wide, Ui, UI};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: *const u16 = w!("BetterNotepadSidebar");
/// Largura padrão e limites, em pixels a 96 dpi.
const DEFAULT_WIDTH: i32 = 220;
const MIN_WIDTH: i32 = 140;
const MAX_WIDTH: i32 = 600;

// Itens do menu de botão direito de um favorito.
const OPEN: usize = 1;
const SHOW_IN_FOLDER: usize = 2;
const REMOVE: usize = 3;

/// Um arquivo favorito, como mostrado na lista.
struct Favorite {
    path: PathBuf,
    name: String,
    folder: String,
    /// O arquivo não foi encontrado na última leitura da lista.
    missing: bool,
}

/// Parte da barra sob o mouse.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Header,
    Item(usize),
    /// Borda direita, que muda a largura.
    Edge,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHOWN: Cell<bool> = const { Cell::new(true) };
    /// Em pixels a 96 dpi.
    static WIDTH: Cell<i32> = const { Cell::new(DEFAULT_WIDTH) };
    /// Seção "Favoritos" recolhida.
    static COLLAPSED: Cell<bool> = const { Cell::new(false) };
    static FAVORITES: RefCell<Vec<Favorite>> = const { RefCell::new(Vec::new()) };
    static HOT: Cell<Option<Spot>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Spot>> = const { Cell::new(None) };
    /// Arrastando a borda: x do mouse e largura no início.
    static RESIZING: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static SCROLL: Cell<i32> = const { Cell::new(0) };
}

// ---------- Estado lembrado ----------

pub fn is_shown() -> bool {
    SHOWN.get()
}

/// Configurações guardadas no banco: "1" ou "0", largura e seção recolhida.
pub fn settings() -> (bool, i32, bool) {
    (SHOWN.get(), WIDTH.get(), COLLAPSED.get())
}

pub fn load_settings(shown: Option<bool>, width: Option<i32>, collapsed: Option<bool>) {
    SHOWN.set(shown.unwrap_or(true));
    WIDTH.set(width.unwrap_or(DEFAULT_WIDTH).clamp(MIN_WIDTH, MAX_WIDTH));
    COLLAPSED.set(collapsed.unwrap_or(false));
}

pub unsafe fn toggle(ui: Ui) {
    SHOWN.set(!SHOWN.get());
    layout(ui);
}

// ---------- Favoritos ----------

/// Relê os favoritos do banco, que é comum a todas as janelas.
pub unsafe fn reload() {
    let favorites = session::favorites()
        .into_iter()
        .map(|text| {
            let path = PathBuf::from(&text);
            let name = path.file_name().map_or_else(|| text.clone(), |n| n.to_string_lossy().into_owned());
            let folder = path.parent().and_then(Path::file_name).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            // Numa pasta de rede fora do ar, consultar congelaria a janela.
            let missing = !text.starts_with("\\\\") && !path.exists();
            Favorite { path, name, folder, missing }
        })
        .collect();
    FAVORITES.set(favorites);
    refresh();
}

pub fn is_favorite(path: &Path) -> bool {
    FAVORITES.with_borrow(|list| list.iter().any(|f| session::same_path(&f.path, path)))
}

/// Marca ou desmarca o arquivo e atualiza a barra e as abas.
pub unsafe fn set_favorite(ui: Ui, path: &Path, on: bool) {
    session::set_favorite(path, on);
    reload();
    InvalidateRect(ui.main, null(), 0);
}

/// O arquivo da aba ativa entra ou sai dos favoritos.
pub unsafe fn toggle_active(ui: Ui) {
    if let Some(path) = tabs::with(|tab| tab.path.clone()) {
        set_favorite(ui, &path, !is_favorite(&path));
    }
}

// ---------- Janela ----------

/// Redesenha a barra (outra aba ativa, outro tema...).
pub fn refresh() {
    let window = WINDOW.get();
    if !window.is_null() {
        unsafe { InvalidateRect(window, null(), 0) };
    }
}

/// Posiciona a barra entre `top` e `bottom` e devolve a largura que ela ocupa (0 se escondida).
pub unsafe fn place(ui: Ui, top: i32, bottom: i32) -> i32 {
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
    // O editor nunca fica com menos da metade da janela.
    let width = scale(ui, WIDTH.get()).min(client.right / 2).max(0);
    SetWindowPos(WINDOW.get(), null_mut(), 0, top, width, (bottom - top).max(0), SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(WINDOW.get(), null(), 0);
    width
}

fn header_height(ui: Ui) -> i32 {
    scale(ui, 30)
}

fn row_height(ui: Ui) -> i32 {
    scale(ui, 26)
}

/// Parte da barra no ponto (coordenadas da barra).
unsafe fn spot_at(ui: Ui, x: i32, y: i32) -> Option<Spot> {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    if x >= client.right - scale(ui, 5) {
        return Some(Spot::Edge);
    }
    let y = y + SCROLL.get();
    let header = header_height(ui);
    if y < header {
        return Some(Spot::Header);
    }
    if COLLAPSED.get() {
        return None;
    }
    let index = ((y - header) / row_height(ui)) as usize;
    (index < FAVORITES.with_borrow(Vec::len)).then_some(Spot::Item(index))
}

/// Altura de todo o conteúdo, para limitar a rolagem.
fn content_height(ui: Ui) -> i32 {
    let rows = if COLLAPSED.get() { 0 } else { FAVORITES.with_borrow(Vec::len).max(2) as i32 };
    header_height(ui) + rows * row_height(ui)
}

unsafe fn scroll_by(ui: Ui, delta: i32) {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let limit = (content_height(ui) - client.bottom).max(0);
    let scroll = (SCROLL.get() + delta).clamp(0, limit);
    if SCROLL.replace(scroll) != scroll {
        refresh();
    }
}

/// Roda do mouse sobre a barra. Tratada no loop de mensagens porque, conforme a configuração do
/// Windows, ela vai para o editor, que tem o foco.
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
        // Capturas da janela (PrintWindow) pedem o desenho assim.
        WM_PRINTCLIENT => paint(ui, hwnd, wparam as HDC),
        WM_ERASEBKGND => return 1,
        WM_SIZE => scroll_by(ui, 0),
        WM_SETCURSOR if HOT.get() == Some(Spot::Edge) || RESIZING.get().is_some() => {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            return 1;
        }
        WM_MOUSEMOVE => {
            if let Some((from, width)) = RESIZING.get() {
                let dpi = scale(ui, 1000).max(1);
                let width = (width + (x - from) * 1000 / dpi).clamp(MIN_WIDTH, MAX_WIDTH);
                if WIDTH.replace(width) != width {
                    layout(ui);
                    UpdateWindow(ui.main);
                }
                return 0;
            }
            let spot = spot_at(ui, x, y);
            if HOT.replace(spot) != spot {
                let mut track =
                    TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut track);
                refresh();
            }
        }
        WM_MOUSELEAVE => {
            if HOT.replace(None).is_some() {
                refresh();
            }
        }
        WM_LBUTTONDOWN => {
            let spot = spot_at(ui, x, y);
            if spot == Some(Spot::Edge) {
                RESIZING.set(Some((x, WIDTH.get())));
            }
            PRESSED.set(spot);
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.replace(None);
            let resized = RESIZING.replace(None).is_some();
            ReleaseCapture();
            if resized || pressed != spot_at(ui, x, y) {
                return 0;
            }
            match pressed {
                Some(Spot::Header) => {
                    COLLAPSED.set(!COLLAPSED.get());
                    scroll_by(ui, 0);
                    refresh();
                }
                Some(Spot::Item(index)) => open(ui, index),
                _ => {}
            }
        }
        WM_CAPTURECHANGED => {
            PRESSED.set(None);
            RESIZING.set(None);
        }
        WM_RBUTTONUP => {
            if let Some(Spot::Item(index)) = spot_at(ui, x, y) {
                item_menu(ui, index, x, y);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

fn path_of(index: usize) -> Option<PathBuf> {
    FAVORITES.with_borrow(|list| list.get(index).map(|f| f.path.clone()))
}

/// Abre o favorito numa aba (ou vai para a aba em que já está aberto).
unsafe fn open(ui: Ui, index: usize) {
    let Some(path) = path_of(index) else {
        return;
    };
    let gone = !path.to_string_lossy().starts_with("\\\\") && !path.exists();
    if gone {
        let text = format!("O arquivo {} não foi encontrado.\n\nRemover dos favoritos?", path.display());
        if message(ui.main, &text, MB_ICONQUESTION | MB_YESNO) == IDYES {
            set_favorite(ui, &path, false);
        } else {
            reload();
        }
        return;
    }
    tabs::open_path(ui, &path);
    SetFocus(ui.view());
}

unsafe fn item_menu(ui: Ui, index: usize, x: i32, y: i32) {
    let Some(path) = path_of(index) else {
        return;
    };
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, OPEN, w!("Abrir"));
    AppendMenuW(menu, MF_STRING, SHOW_IN_FOLDER, w!("Abrir pasta do arquivo"));
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, REMOVE, w!("Remover dos favoritos"));
    let mut point = POINT { x, y };
    ClientToScreen(WINDOW.get(), &mut point);
    let chosen = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, point.x, point.y, 0, ui.main, null());
    DestroyMenu(menu);
    match chosen as usize {
        OPEN => open(ui, index),
        SHOW_IN_FOLDER => pathbar::show_in_folder(ui, &path),
        REMOVE => set_favorite(ui, &path, false),
        _ => {}
    }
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
    let icons = CreateFontW(
        -scale(ui, 12), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0,
        w!("Segoe MDL2 Assets"),
    );
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &client, colors.bar);
    let text = |label: &str, mut rect: RECT, color: COLORREF, flags: u32| {
        SetTextColor(memory, color);
        DrawTextW(memory, wide(label).as_ptr(), -1, &mut rect, flags | DT_NOPREFIX);
    };
    let line = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
    let icon = |glyph: &str, rect: RECT, color: COLORREF| {
        let old = SelectObject(memory, icons);
        text(glyph, rect, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(memory, old);
    };

    let edge = client.right - 1;
    let padding = scale(ui, 10);
    let hot = HOT.get();
    let mut top = -SCROLL.get();
    let header = RECT { left: 0, top, right: edge, bottom: top + header_height(ui) };
    if hot == Some(Spot::Header) {
        theme::fill(memory, &header, colors.line);
    }
    let chevron = RECT { left: padding / 2, right: padding / 2 + scale(ui, 20), ..header };
    icon(if COLLAPSED.get() { "\u{E76C}" } else { "\u{E70D}" }, chevron, colors.bar_text);
    let count = FAVORITES.with_borrow(Vec::len);
    let title = if count > 0 { format!("FAVORITOS ({count})") } else { "FAVORITOS".to_owned() };
    text(&title, RECT { left: chevron.right + scale(ui, 4), ..header }, colors.bar_text, DT_LEFT | line);
    top = header.bottom;

    if !COLLAPSED.get() {
        let active = tabs::with(|tab| tab.path.clone());
        let row = row_height(ui);
        FAVORITES.with_borrow(|list| {
            if list.is_empty() {
                let hint = RECT { left: padding, top: top + scale(ui, 4), right: edge - padding, bottom: client.bottom };
                let tip = "Nenhum favorito. Clique com o botão direito numa aba e escolha Adicionar aos favoritos.";
                text(tip, hint, colors.disabled, DT_LEFT | DT_WORDBREAK);
            }
            for (index, favorite) in list.iter().enumerate() {
                let rect = RECT { left: 0, top, right: edge, bottom: top + row };
                top += row;
                if rect.bottom < 0 || rect.top > client.bottom {
                    continue;
                }
                let current = active.as_deref().is_some_and(|p| session::same_path(p, &favorite.path));
                if current {
                    theme::fill(memory, &rect, colors.background);
                } else if hot == Some(Spot::Item(index)) {
                    theme::fill(memory, &rect, colors.line);
                }
                let star = RECT { left: padding + scale(ui, 4), right: padding + scale(ui, 22), ..rect };
                icon("\u{E735}", star, if favorite.missing { colors.disabled } else { theme::star() });
                let color = if favorite.missing { colors.disabled } else if current { colors.text } else { colors.bar_text };
                let mut name_rect = RECT { left: star.right + scale(ui, 6), right: edge - padding, ..rect };
                // Nome e, mais apagada, a pasta, para distinguir arquivos de mesmo nome.
                let mut size: SIZE = zeroed();
                let name: Vec<u16> = favorite.name.encode_utf16().collect();
                GetTextExtentPoint32W(memory, name.as_ptr(), name.len() as i32, &mut size);
                text(&favorite.name, name_rect, color, DT_LEFT | line);
                name_rect.left += size.cx + scale(ui, 8);
                if name_rect.left < name_rect.right && !favorite.folder.is_empty() {
                    text(&favorite.folder, name_rect, colors.disabled, DT_LEFT | line);
                }
            }
        });
    }
    // Borda direita, que também é a alça para mudar a largura.
    let border = if hot == Some(Spot::Edge) || RESIZING.get().is_some() { colors.disabled } else { colors.line };
    theme::fill(memory, &RECT { left: edge, ..client }, border);

    BitBlt(dc, 0, 0, client.right, client.bottom, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(icons);
    DeleteObject(font);
    DeleteObject(bitmap);
    DeleteDC(memory);
}
