//! Barra lateral, à esquerda do editor: por enquanto só a seção "Favoritos", com os grupos de abas
//! e os arquivos marcados como favoritos (botão direito no grupo ou na aba). Pode ser escondida e
//! ter a largura ajustada arrastando a borda direita.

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
const REOPEN: usize = 4;

/// Um arquivo favorito, como mostrado na lista.
struct Favorite {
    path: PathBuf,
    name: String,
    folder: String,
    /// O arquivo não foi encontrado na última leitura da lista.
    missing: bool,
}

/// Linha da seção "Favoritos": primeiro os grupos, depois os arquivos.
enum Row {
    /// Grupo favorito; aberto (`listed`), é seguido pelas abas dele.
    Group { id: i64, name: String, color: COLORREF, listed: bool, count: usize },
    /// Aba de um grupo favorito: some da lista quando sai do grupo.
    GroupTab { id: i64, group: i64, name: String, color: COLORREF, path: Option<PathBuf> },
    /// Grupo favorito que foi fechado (índice em `CLOSED`); um clique o reabre.
    Closed { index: usize, name: String, count: usize },
    /// Índice em `FAVORITES`.
    File(usize),
}

/// Linha sendo arrastada para mudar de lugar.
#[derive(Clone, Copy)]
struct Drag {
    /// Índice em `rows()` da linha arrastada.
    row: usize,
    /// y do mouse ao apertar e agora.
    start: i32,
    y: i32,
    /// Já andou o bastante para ser um arrasto, e não um clique.
    moving: bool,
}

/// Parte da barra sob o mouse.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Header,
    /// Índice em `rows()`.
    Row(usize),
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
    /// Grupos favoritos fechados, de todas as janelas.
    static CLOSED: RefCell<Vec<session::ClosedGroup>> = const { RefCell::new(Vec::new()) };
    static HOT: Cell<Option<Spot>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Spot>> = const { Cell::new(None) };
    /// Arrastando a borda: x do mouse e largura no início.
    static RESIZING: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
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
    CLOSED.set(session::closed_groups());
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

/// As linhas da seção, montadas na hora a partir dos favoritos e das abas.
fn rows() -> Vec<Row> {
    if COLLAPSED.get() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for group in tabs::favorite_groups() {
        let name = if group.name.is_empty() { "(sem nome)".to_owned() } else { group.name };
        let (id, color, listed, count) = (group.id, group.color, group.listed, group.tabs.len());
        rows.push(Row::Group { id, name, color, listed, count });
        if listed {
            let tab = |t: tabs::GroupTab| Row::GroupTab { id: t.id, group: id, name: t.name, color, path: t.path };
            rows.extend(group.tabs.into_iter().map(tab));
        }
    }
    CLOSED.with_borrow(|closed| {
        for (index, group) in closed.iter().enumerate() {
            let name = if group.name.is_empty() { "(sem nome)".to_owned() } else { group.name.clone() };
            rows.push(Row::Closed { index, name, count: group.paths.len() });
        }
    });
    rows.extend((0..FAVORITES.with_borrow(Vec::len)).map(Row::File));
    rows
}

/// Linhas que podem trocar de lugar com a do índice: os arquivos entre si e as abas de um grupo
/// dentro do grupo. Devolve a primeira e a última do bloco.
fn block(rows: &[Row], index: usize) -> Option<(usize, usize)> {
    let same = |row: &Row| match (&rows[index], row) {
        (Row::File(_), Row::File(_)) => true,
        (Row::GroupTab { group: a, .. }, Row::GroupTab { group: b, .. }) => a == b,
        _ => false,
    };
    if !same(&rows[index]) {
        return None;
    }
    let first = (0..=index).rev().take_while(|&i| same(&rows[i])).last()?;
    let last = (index..rows.len()).take_while(|&i| same(&rows[i])).last()?;
    Some((first, last))
}

/// Onde a linha arrastada cairia: primeira linha do bloco e posição dentro dele (0 a n).
fn drop_slot(ui: Ui, rows: &[Row], drag: Drag) -> Option<(usize, usize)> {
    let (first, last) = block(rows, drag.row)?;
    let row = row_height(ui);
    let y = drag.y + SCROLL.get() - header_height(ui) - first as i32 * row;
    let slot = ((y + row / 2) / row).clamp(0, (last - first + 1) as i32);
    Some((first, slot as usize))
}

/// Solta a linha arrastada no lugar indicado pelo mouse.
unsafe fn drop_row(ui: Ui, drag: Drag) {
    let rows = rows();
    let Some((first, slot)) = drop_slot(ui, &rows, drag) else {
        return;
    };
    let from = drag.row - first;
    let to = if slot > from { slot - 1 } else { slot };
    if to == from {
        return;
    }
    match rows[drag.row] {
        Row::File(_) => {
            session::move_favorite(from, to);
            reload();
        }
        Row::GroupTab { group, .. } => tabs::move_in_sidebar(ui, group, from, to),
        _ => {}
    }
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
    let index = ((y - header) / row_height(ui)) as usize;
    (index < rows().len()).then_some(Spot::Row(index))
}

/// Altura de todo o conteúdo, para limitar a rolagem.
fn content_height(ui: Ui) -> i32 {
    let rows = if COLLAPSED.get() { 0 } else { rows().len().max(2) as i32 };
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
            if let Some(mut drag) = DRAG.get() {
                drag.y = y;
                drag.moving |= (y - drag.start).abs() > scale(ui, 4);
                DRAG.set(Some(drag));
                if drag.moving {
                    refresh();
                    return 0;
                }
            }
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
            if let Some(Spot::Row(row)) = spot {
                if block(&rows(), row).is_some() {
                    DRAG.set(Some(Drag { row, start: y, y, moving: false }));
                }
            }
            PRESSED.set(spot);
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            let pressed = PRESSED.replace(None);
            let resized = RESIZING.replace(None).is_some();
            let drag = DRAG.replace(None);
            ReleaseCapture();
            if let Some(drag) = drag.filter(|d| d.moving) {
                drop_row(ui, drag);
                refresh();
                return 0;
            }
            if resized || pressed != spot_at(ui, x, y) {
                return 0;
            }
            match pressed {
                Some(Spot::Header) => {
                    COLLAPSED.set(!COLLAPSED.get());
                    scroll_by(ui, 0);
                    refresh();
                }
                Some(Spot::Row(index)) => match rows().get(index) {
                    Some(&Row::Group { id, listed, .. }) => tabs::set_group_listed(ui, id, !listed),
                    Some(&Row::GroupTab { id, .. }) => {
                        tabs::go_to(ui, id);
                        SetFocus(ui.view());
                    }
                    Some(&Row::File(file)) => open(ui, file),
                    Some(&Row::Closed { index, .. }) => {
                        tabs::reopen_group(ui, index);
                        SetFocus(ui.view());
                    }
                    None => {}
                },
                _ => {}
            }
        }
        WM_CAPTURECHANGED => {
            PRESSED.set(None);
            RESIZING.set(None);
            if DRAG.replace(None).is_some_and(|d| d.moving) {
                refresh();
            }
        }
        WM_RBUTTONUP => {
            if let Some(Spot::Row(index)) = spot_at(ui, x, y) {
                match rows().get(index) {
                    Some(&Row::Group { id, .. }) => group_menu(ui, id, x, y),
                    Some(&Row::File(file)) => item_menu(ui, file, x, y),
                    Some(&Row::Closed { index, .. }) => closed_menu(ui, index, x, y),
                    _ => {}
                }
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

/// Mostra o menu sob o mouse e devolve o item escolhido (0 se nenhum).
unsafe fn popup(ui: Ui, menu: HMENU, x: i32, y: i32) -> usize {
    let mut point = POINT { x, y };
    ClientToScreen(WINDOW.get(), &mut point);
    let chosen = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, point.x, point.y, 0, ui.main, null());
    DestroyMenu(menu);
    chosen as usize
}

unsafe fn group_menu(ui: Ui, group: i64, x: i32, y: i32) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, REMOVE, w!("Remover dos favoritos"));
    if popup(ui, menu, x, y) == REMOVE {
        tabs::set_group_favorite(ui, group, false);
    }
}

unsafe fn closed_menu(ui: Ui, index: usize, x: i32, y: i32) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, REOPEN, w!("Reabrir o grupo"));
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, REMOVE, w!("Remover dos favoritos"));
    match popup(ui, menu, x, y) {
        REOPEN => {
            tabs::reopen_group(ui, index);
            SetFocus(ui.view());
        }
        REMOVE => {
            session::remove_closed_group(index);
            reload();
        }
        _ => {}
    }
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
    match popup(ui, menu, x, y) {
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
    let count = FAVORITES.with_borrow(Vec::len) + tabs::favorite_groups().len() + CLOSED.with_borrow(Vec::len);
    let title = if count > 0 { format!("FAVORITOS ({count})") } else { "FAVORITOS".to_owned() };
    text(&title, RECT { left: chevron.right + scale(ui, 4), ..header }, colors.bar_text, DT_LEFT | line);
    top = header.bottom;

    if !COLLAPSED.get() {
        let active = tabs::with(|tab| tab.path.clone());
        let active_id = tabs::active_id();
        let row = row_height(ui);
        let rows = rows();
        if rows.is_empty() {
            let hint = RECT { left: padding, top: top + scale(ui, 4), right: edge - padding, bottom: client.bottom };
            let tip = "Nenhum favorito. Clique com o botão direito numa aba ou num grupo e escolha Adicionar aos favoritos.";
            text(tip, hint, colors.disabled, DT_LEFT | DT_WORDBREAK);
        }
        // Fundo da linha: a da aba ativa fica destacada, inclusive nos dois lugares em que ela
        // pode aparecer (no grupo e entre os arquivos).
        let background = |rect: &RECT, index: usize, current: bool| {
            if current {
                theme::fill(memory, rect, colors.background);
            } else if hot == Some(Spot::Row(index)) {
                theme::fill(memory, rect, colors.line);
            }
        };
        // Nome e, mais apagado, um complemento (pasta ou quantidade de abas).
        let name_and_note = |mut rect: RECT, name: &str, color: COLORREF, note: &str| {
            let mut size: SIZE = zeroed();
            let units: Vec<u16> = name.encode_utf16().collect();
            GetTextExtentPoint32W(memory, units.as_ptr(), units.len() as i32, &mut size);
            text(name, rect, color, DT_LEFT | line);
            rect.left += size.cx + scale(ui, 8);
            if rect.left < rect.right && !note.is_empty() {
                text(note, rect, colors.disabled, DT_LEFT | line);
            }
        };
        let star_at = |left: i32, rect: &RECT| RECT { left, right: left + scale(ui, 18), ..*rect };
        FAVORITES.with_borrow(|list| {
            for (index, item) in rows.iter().enumerate() {
                let rect = RECT { left: 0, top, right: edge, bottom: top + row };
                top += row;
                if rect.bottom < 0 || rect.top > client.bottom {
                    continue;
                }
                let favorite = match *item {
                    Row::Group { ref name, color, listed, count, .. } => {
                        background(&rect, index, false);
                        let chevron = RECT { left: padding / 2, right: padding / 2 + scale(ui, 20), ..rect };
                        icon(if listed { "\u{E70D}" } else { "\u{E76C}" }, chevron, colors.bar_text);
                        let star = star_at(chevron.right, &rect);
                        icon("\u{E735}", star, theme::star());
                        let tabs = if count == 1 { "1 aba".to_owned() } else { format!("{count} abas") };
                        let room = RECT { left: star.right + scale(ui, 6), right: edge - padding, ..rect };
                        name_and_note(room, name, color, &tabs);
                        continue;
                    }
                    Row::Closed { ref name, count, index: closed } => {
                        background(&rect, index, false);
                        let color = CLOSED.with_borrow(|list| theme::group_color(list[closed].color));
                        // Sem seta: o grupo não abre aqui, só reabre nas abas.
                        let mark = RECT { left: padding / 2, right: padding / 2 + scale(ui, 20), ..rect };
                        icon("\u{E81C}", mark, colors.disabled);
                        let star = star_at(mark.right, &rect);
                        icon("\u{E735}", star, theme::star());
                        let files = if count == 1 { "fechado · 1 arquivo".to_owned() } else { format!("fechado · {count} arquivos") };
                        let room = RECT { left: star.right + scale(ui, 6), right: edge - padding, ..rect };
                        name_and_note(room, name, color, &files);
                        continue;
                    }
                    Row::GroupTab { id, ref name, color, ref path, .. } => {
                        let current = id == active_id;
                        background(&rect, index, current);
                        // Um traço da cor do grupo liga a aba a ele.
                        let x = padding / 2 + scale(ui, 10);
                        let mark = RECT { left: x, right: x + scale(ui, 2), top: rect.top + scale(ui, 3), bottom: rect.bottom - scale(ui, 3) };
                        theme::fill(memory, &mark, color);
                        // A estrela só nas abas cujo arquivo também é favorito; o espaço fica nas outras.
                        let star = star_at(x + scale(ui, 10), &rect);
                        if path.as_deref().is_some_and(is_favorite) {
                            icon("\u{E735}", star, theme::star());
                        }
                        let folder = path
                            .as_deref()
                            .and_then(Path::parent)
                            .and_then(Path::file_name)
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let room = RECT { left: star.right + scale(ui, 6), right: edge - padding, ..rect };
                        name_and_note(room, name, if current { colors.text } else { colors.bar_text }, &folder);
                        continue;
                    }
                    Row::File(file) => &list[file],
                };
                let current = active.as_deref().is_some_and(|p| session::same_path(p, &favorite.path));
                background(&rect, index, current);
                let star = RECT { left: padding + scale(ui, 4), right: padding + scale(ui, 22), ..rect };
                icon("\u{E735}", star, if favorite.missing { colors.disabled } else { theme::star() });
                let color = if favorite.missing { colors.disabled } else if current { colors.text } else { colors.bar_text };
                // A pasta distingue arquivos de mesmo nome.
                let room = RECT { left: star.right + scale(ui, 6), right: edge - padding, ..rect };
                name_and_note(room, &favorite.name, color, &favorite.folder);
            }
        });
    }
    // Onde a linha arrastada vai cair.
    if let Some(drag) = DRAG.get().filter(|d| d.moving) {
        if let Some((first, slot)) = drop_slot(ui, &rows(), drag) {
            let y = header_height(ui) + (first + slot) as i32 * row_height(ui) - SCROLL.get();
            let thickness = scale(ui, 2);
            let mark = RECT { left: padding / 2, top: y - thickness / 2, right: edge - padding / 2, bottom: y - thickness / 2 + thickness };
            theme::fill(memory, &mark, colors.text);
        }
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
