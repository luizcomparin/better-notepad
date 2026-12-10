//! Barra lateral, à esquerda do editor: a seção "Favoritos", com os grupos de abas e os arquivos
//! marcados como favoritos (botão direito no grupo ou na aba), e abaixo dela as pastas fixadas
//! (`explorer`). Pode ser escondida e ter a largura ajustada arrastando a borda direita.

use super::{explorer, layout, message, pathbar, scale, session, status_font, tabs, theme, wide, Ui, UI};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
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
// Itens dos menus do navegador de pastas.
const CHOOSE: usize = 5;
const REFRESH: usize = 6;
const UNPIN: usize = 7;
const FAVORITE: usize = 8;
const PIN: usize = 9;
/// Dica do botão das pastas fixadas.
const CHOOSE_TIP: &str = "Selecionar pasta";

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
    /// Índice da linha arrastada: em `rows()` ou, com `entry`, em `explorer::lines()`.
    row: usize,
    /// Arquivo arrastado da árvore da pasta.
    entry: bool,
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
    /// Título da seção da pasta.
    FolderHeader,
    /// Botão "Selecionar pasta", no título da seção.
    FolderButton,
    /// Aviso de nenhuma pasta fixada; um clique seleciona uma.
    FolderHint,
    /// Índice em `explorer::lines()`.
    Entry(usize),
    /// Botão "Selecionar pasta" na linha de uma pasta fixada (índice em `explorer::lines()`).
    EntryButton(usize),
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
    /// Dica flutuante do que está sob o mouse (`tip_at`), criada na primeira vez que há o que mostrar.
    static TIP: Cell<HWND> = const { Cell::new(null_mut()) };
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
    // Grupos abertos e fechados, juntos, na ordem escolhida pelo usuário (`rank`).
    let mut units: Vec<(i64, Vec<Row>)> = Vec::new();
    for group in tabs::favorite_groups() {
        let name = if group.name.is_empty() { "(sem nome)".to_owned() } else { group.name };
        let (id, color, listed, count) = (group.id, group.color, group.listed, group.tabs.len());
        let mut unit = vec![Row::Group { id, name, color, listed, count }];
        if listed {
            let tab = |t: tabs::GroupTab| Row::GroupTab { id: t.id, group: id, name: t.name, color, path: t.path };
            unit.extend(group.tabs.into_iter().map(tab));
        }
        units.push((group.rank, unit));
    }
    CLOSED.with_borrow(|closed| {
        for (index, group) in closed.iter().enumerate() {
            let name = if group.name.is_empty() { "(sem nome)".to_owned() } else { group.name.clone() };
            units.push((group.rank, vec![Row::Closed { index, name, count: group.paths.len() }]));
        }
    });
    units.sort_by_key(|unit| unit.0);
    let mut rows: Vec<Row> = units.into_iter().flat_map(|unit| unit.1).collect();
    rows.extend((0..FAVORITES.with_borrow(Vec::len)).map(Row::File));
    rows
}

// ---------- Arrastar para reordenar ----------

/// Para onde a linha arrastada vai.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// Entre os grupos, nesta posição (0 a n).
    GroupAt(usize),
    /// Dentro do grupo, nesta posição da barra lateral.
    InGroup { group: i64, at: usize },
    /// Entre os arquivos, nesta posição.
    Files(usize),
}

/// Lugar onde a linha arrastada pode cair. `quarter`: altura em quartos de linha, contada do
/// começo da lista (4 é a divisa entre a primeira e a segunda linha).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    quarter: i32,
    target: Target,
    /// Dentro de um grupo aberto: a marca fica recuada.
    indent: bool,
    /// Grupo fechado na lista: a linha dele fica marcada, e a aba vai para o fim do grupo.
    onto: Option<usize>,
}

/// Os lugares em que a linha `dragged` pode cair (`None`: um arquivo vindo da árvore da pasta).
/// Grupos só trocam de lugar com grupos. Abas e arquivos vão para qualquer grupo aberto ou para os
/// arquivos (as abas sem arquivo, não).
fn slots(rows: &[Row], dragged: Option<usize>) -> Vec<Slot> {
    let slot = |quarter, target| Slot { quarter, target, indent: false, onto: None };
    let first_file = rows.iter().position(|r| matches!(r, Row::File(_))).unwrap_or(rows.len());
    let mut slots = Vec::new();
    match dragged.map(|i| &rows[i]) {
        Some(Row::Group { .. } | Row::Closed { .. }) => {
            let starts = rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Group { .. } | Row::Closed { .. }));
            for (k, (start, _)) in starts.enumerate() {
                slots.push(slot(4 * start as i32, Target::GroupAt(k)));
            }
            slots.push(slot(4 * first_file as i32, Target::GroupAt(slots.len())));
        }
        _ => {
            for (i, row) in rows.iter().enumerate() {
                let Row::Group { id, listed, count, .. } = *row else {
                    continue;
                };
                if listed {
                    for at in 0..=count {
                        let boundary = 4 * (i + 1 + at) as i32;
                        // A última divisa do grupo é também a da linha seguinte: fica um pouco acima.
                        let quarter = if at == count { boundary - 1 } else { boundary };
                        slots.push(Slot { indent: true, ..slot(quarter, Target::InGroup { group: id, at }) });
                    }
                } else {
                    slots.push(Slot { onto: Some(i), ..slot(4 * i as i32 + 2, Target::InGroup { group: id, at: count }) });
                }
            }
            let has_path = !matches!(dragged.map(|i| &rows[i]), Some(Row::GroupTab { path: None, .. }));
            if has_path {
                let files = rows.len() - first_file;
                for k in 0..=files {
                    let boundary = 4 * (first_file + k) as i32;
                    slots.push(slot(if k == 0 { boundary + 1 } else { boundary }, Target::Files(k)));
                }
            }
        }
    }
    slots
}

/// O lugar mais perto do mouse (`quarter` em quartos de linha).
fn nearest(slots: &[Slot], quarter: i32) -> Option<Slot> {
    slots.iter().copied().min_by_key(|s| (s.quarter - quarter).abs())
}

/// Lugar sob o mouse para a linha arrastada. Sobre a seção da pasta, nenhum: soltar ali cancela.
fn drop_slot(ui: Ui, rows: &[Row], drag: Drag) -> Option<Slot> {
    let y = drag.y + SCROLL.get();
    if y >= folder_top(ui, rows) {
        return None;
    }
    let dragged = (!drag.entry).then_some(drag.row);
    nearest(&slots(rows, dragged), (y - header_height(ui)) * 4 / row_height(ui).max(1))
}

/// Solta a linha arrastada. A aba levada do grupo para os arquivos sai do grupo, a não ser com
/// Ctrl (`copy`). O arquivo levado para um grupo entra nele e continua favorito.
unsafe fn drop_row(ui: Ui, drag: Drag, copy: bool) {
    let rows = rows();
    let Some(slot) = drop_slot(ui, &rows, drag) else {
        return;
    };
    let before = |from: usize, slot: usize| if slot > from { slot - 1 } else { slot };
    if drag.entry {
        let Some(line) = explorer::lines().into_iter().nth(drag.row) else {
            return;
        };
        match slot.target {
            Target::Files(k) => {
                session::set_favorite_at(&line.entry.path, k);
                reload();
                InvalidateRect(ui.main, null(), 0);
            }
            Target::InGroup { group, at } => open_in_group(ui, &line.entry.path, group, at),
            Target::GroupAt(_) => {}
        }
        return;
    }
    match (&rows[drag.row], slot.target) {
        (Row::Group { .. } | Row::Closed { .. }, Target::GroupAt(k)) => {
            #[derive(Clone, Copy)]
            enum Unit {
                Open(i64),
                Closed(usize),
            }
            let unit = |row: &Row| match *row {
                Row::Group { id, .. } => Some(Unit::Open(id)),
                Row::Closed { index, .. } => Some(Unit::Closed(index)),
                _ => None,
            };
            let units: Vec<Unit> = rows.iter().filter_map(unit).collect();
            let from = rows[..drag.row].iter().filter_map(unit).count();
            let to = before(from, k);
            if to == from {
                return;
            }
            let units = session::moved(units, from, to);
            let mut open = Vec::new();
            let mut closed = Vec::new();
            for (rank, unit) in units.into_iter().enumerate() {
                match unit {
                    Unit::Open(id) => open.push((id, rank as i64)),
                    Unit::Closed(index) => closed.push((index, rank as i64)),
                }
            }
            session::set_closed_ranks(&closed);
            tabs::set_group_ranks(ui, &open);
            reload();
        }
        (&Row::GroupTab { id, group, .. }, Target::InGroup { group: to_group, at }) => {
            if to_group == group {
                let start = rows.iter().position(|r| matches!(r, Row::Group { id, .. } if *id == group)).unwrap_or(0) + 1;
                let from = drag.row - start;
                let to = before(from, at);
                if to != from {
                    tabs::move_in_sidebar(ui, group, from, to);
                }
            } else {
                tabs::move_to_group(ui, id, Some(to_group), at);
            }
        }
        (Row::GroupTab { id, path: Some(path), .. }, Target::Files(k)) => {
            session::set_favorite_at(path, k);
            if !copy {
                tabs::move_to_group(ui, *id, None, 0);
            }
            reload();
            InvalidateRect(ui.main, null(), 0);
        }
        (&Row::File(file), Target::Files(k)) => {
            let to = before(file, k);
            if to != file {
                session::move_favorite(file, to);
                reload();
            }
        }
        (&Row::File(file), Target::InGroup { group, at }) => {
            // O arquivo continua favorito: a aba aparece no grupo e entre os arquivos (pedido do usuário).
            if let Some(path) = path_of(file) {
                open_in_group(ui, &path, group, at);
            }
        }
        _ => {}
    }
}

/// Abre o arquivo numa aba e o leva para o grupo, na posição `at` da barra lateral.
unsafe fn open_in_group(ui: Ui, path: &Path, group: i64, at: usize) {
    if !path.to_string_lossy().starts_with("\\\\") && !path.exists() {
        message(ui.main, &format!("O arquivo {} não foi encontrado.", path.display()), MB_ICONINFORMATION);
        return;
    }
    tabs::open_path(ui, path);
    if !tabs::with(|tab| tab.path.as_deref().is_some_and(|p| session::same_path(p, path))) {
        return;
    }
    tabs::move_to_group(ui, tabs::active_id(), Some(group), at);
    reload();
    InvalidateRect(ui.main, null(), 0);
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
    let row = row_height(ui);
    let rows = rows();
    let folder = folder_top(ui, &rows);
    if y < folder {
        let index = ((y - header) / row) as usize;
        return (index < rows.len()).then_some(Spot::Row(index));
    }
    let on_button = x >= button_left(ui, client.right - 1);
    if y < folder + header {
        return Some(if on_button { Spot::FolderButton } else { Spot::FolderHeader });
    }
    let y = y - folder - header;
    if explorer::is_collapsed() {
        return None;
    }
    if explorer::roots().is_empty() {
        return (y < 2 * row).then_some(Spot::FolderHint);
    }
    let index = (y / row) as usize;
    let lines = explorer::lines();
    let line = lines.get(index)?;
    Some(if line.root.is_some() && on_button { Spot::EntryButton(index) } else { Spot::Entry(index) })
}

/// Começo do botão "Selecionar pasta" numa faixa que termina em `right`.
fn button_left(ui: Ui, right: i32) -> i32 {
    right - scale(ui, 4) - scale(ui, 26)
}

/// Retângulo do botão "Selecionar pasta" sob `spot`, nas coordenadas da barra.
unsafe fn button_rect(ui: Ui, spot: Spot) -> Option<RECT> {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let top = folder_top(ui, &rows()) - SCROLL.get();
    let (top, bottom) = match spot {
        Spot::FolderButton => (top, top + header_height(ui)),
        Spot::EntryButton(index) => {
            let top = top + header_height(ui) + index as i32 * row_height(ui);
            (top, top + row_height(ui))
        }
        _ => return None,
    };
    let right = client.right - 1;
    Some(RECT { left: button_left(ui, right), top, right: right - scale(ui, 4), bottom })
}

/// Texto e lugar da dica do que está sob o mouse: o nome inteiro ou o caminho, que podem não
/// caber na linha, e o nome dos botões "Selecionar pasta".
unsafe fn tip_at(ui: Ui, spot: Spot) -> Option<(RECT, String)> {
    if let Some(rect) = button_rect(ui, spot) {
        return Some((rect, CHOOSE_TIP.to_owned()));
    }
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let row = row_height(ui);
    let line = |top: i32| RECT { left: 0, top, right: client.right - scale(ui, 5), bottom: top + row };
    match spot {
        Spot::Row(index) => {
            let text = match rows().into_iter().nth(index)? {
                Row::Group { name, count, .. } => format!("{name} · {}", if count == 1 { "1 aba".to_owned() } else { format!("{count} abas") }),
                Row::GroupTab { name, path, .. } => path.map_or(name, |p| p.display().to_string()),
                Row::Closed { name, count, .. } => {
                    format!("{name} · fechado · {}", if count == 1 { "1 arquivo".to_owned() } else { format!("{count} arquivos") })
                }
                Row::File(file) => path_of(file)?.display().to_string(),
            };
            Some((line(header_height(ui) + index as i32 * row - SCROLL.get()), text))
        }
        Spot::Entry(index) => {
            let entry = explorer::lines().into_iter().nth(index)?;
            let top = folder_top(ui, &rows()) + header_height(ui) + index as i32 * row - SCROLL.get();
            let mut rect = line(top);
            if entry.root.is_some() {
                // O botão tem a dica dele.
                rect.right = button_left(ui, client.right - 1);
            }
            Some((rect, entry.entry.path.display().to_string()))
        }
        _ => None,
    }
}

/// Põe a dica sobre o que está sob o mouse, ou a tira.
unsafe fn update_tip(ui: Ui) {
    let tip = HOT.get().and_then(|spot| tip_at(ui, spot));
    super::hover_tip(&TIP, WINDOW.get(), tip.as_ref().map(|(rect, text)| (*rect, text.as_str())));
}

/// O tema mudou.
pub unsafe fn restyle() {
    if !TIP.get().is_null() {
        theme::style_tooltip(TIP.get());
    }
}

/// Linhas ocupadas pela seção "Favoritos": o aviso de lista vazia ocupa duas.
fn favorite_lines(rows: &[Row]) -> i32 {
    if COLLAPSED.get() {
        0
    } else if rows.is_empty() {
        2
    } else {
        rows.len() as i32
    }
}

/// Topo do título da seção da pasta, contado do começo do conteúdo.
fn folder_top(ui: Ui, rows: &[Row]) -> i32 {
    header_height(ui) + favorite_lines(rows) * row_height(ui)
}

/// Linhas ocupadas pela árvore: o aviso de nenhuma pasta fixada ocupa duas.
fn folder_lines(lines: &[explorer::Line]) -> i32 {
    if explorer::is_collapsed() {
        0
    } else if explorer::roots().is_empty() {
        2
    } else {
        lines.len() as i32
    }
}

/// Altura de todo o conteúdo, para limitar a rolagem.
fn content_height(ui: Ui) -> i32 {
    folder_top(ui, &rows()) + header_height(ui) + folder_lines(&explorer::lines()) * row_height(ui)
}

unsafe fn scroll_by(ui: Ui, delta: i32) {
    let mut client: RECT = zeroed();
    GetClientRect(WINDOW.get(), &mut client);
    let limit = (content_height(ui) - client.bottom).max(0);
    let scroll = (SCROLL.get() + delta).clamp(0, limit);
    if SCROLL.replace(scroll) != scroll {
        // Os botões saíram do lugar: a dica volta quando o mouse andar.
        HOT.set(None);
        update_tip(ui);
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
                RESIZING.set(Some((x, WIDTH.get())));
            }
            if let Some(Spot::Row(row)) = spot {
                DRAG.set(Some(Drag { row, entry: false, start: y, y, moving: false }));
            }
            // Arquivos da árvore podem ser levados para os favoritos; pastas, não.
            if let Some(Spot::Entry(row)) = spot {
                if explorer::lines().get(row).is_some_and(|l| !l.entry.dir) {
                    DRAG.set(Some(Drag { row, entry: true, start: y, y, moving: false }));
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
                const MK_CONTROL: usize = 8;
                drop_row(ui, drag, wparam & MK_CONTROL != 0);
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
                Some(Spot::FolderHeader) => {
                    explorer::toggle_collapsed();
                    scroll_by(ui, 0);
                    refresh();
                }
                Some(Spot::FolderButton | Spot::FolderHint) => explorer::choose(ui, None),
                Some(Spot::EntryButton(index)) => {
                    if let Some(line) = explorer::lines().get(index) {
                        explorer::choose(ui, Some(&line.entry.path));
                    }
                }
                Some(Spot::Entry(index)) => {
                    if let Some(line) = explorer::lines().get(index) {
                        open_entry(ui, line);
                    }
                }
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
            match spot_at(ui, x, y) {
                Some(Spot::FolderHeader | Spot::FolderButton | Spot::FolderHint) => folder_menu(ui, x, y),
                Some(Spot::Entry(index) | Spot::EntryButton(index)) => {
                    if let Some(line) = explorer::lines().into_iter().nth(index) {
                        entry_menu(ui, &line, x, y);
                    }
                }
                _ => {}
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

/// Clique num item da árvore: a pasta abre ou fecha; o arquivo abre numa aba.
unsafe fn open_entry(ui: Ui, line: &explorer::Line) {
    let entry = &line.entry;
    if entry.dir {
        explorer::toggle(&entry.path, line.root.is_some());
        scroll_by(ui, 0);
        refresh();
    } else if entry.path.exists() {
        tabs::open_path(ui, &entry.path);
        SetFocus(ui.view());
    } else {
        // Apagado depois da última leitura.
        explorer::forget();
        refresh();
    }
}

unsafe fn folder_menu(ui: Ui, x: i32, y: i32) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, CHOOSE, w!("Selecionar pasta..."));
    if !explorer::roots().is_empty() {
        AppendMenuW(menu, MF_STRING, REFRESH, w!("Atualizar"));
    }
    match popup(ui, menu, x, y) {
        CHOOSE => explorer::choose(ui, None),
        REFRESH => explorer::forget(),
        _ => {}
    }
    scroll_by(ui, 0);
    refresh();
}

unsafe fn entry_menu(ui: Ui, line: &explorer::Line, x: i32, y: i32) {
    let entry = &line.entry;
    let menu = CreatePopupMenu();
    let favorite = is_favorite(&entry.path);
    if line.root.is_some() {
        AppendMenuW(menu, MF_STRING, CHOOSE, w!("Selecionar pasta..."));
        AppendMenuW(menu, MF_STRING, SHOW_IN_FOLDER, w!("Abrir no Explorador de Arquivos"));
        AppendMenuW(menu, MF_STRING, REFRESH, w!("Atualizar"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, UNPIN, w!("Desafixar a pasta"));
    } else if entry.dir {
        AppendMenuW(menu, MF_STRING, PIN, w!("Fixar esta pasta"));
        AppendMenuW(menu, MF_STRING, SHOW_IN_FOLDER, w!("Abrir no Explorador de Arquivos"));
    } else {
        AppendMenuW(menu, MF_STRING, OPEN, w!("Abrir"));
        AppendMenuW(menu, MF_STRING, SHOW_IN_FOLDER, w!("Abrir pasta do arquivo"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let label = if favorite { w!("Remover dos favoritos") } else { w!("Adicionar aos favoritos") };
        AppendMenuW(menu, MF_STRING, FAVORITE, label);
    }
    match popup(ui, menu, x, y) {
        OPEN => open_entry(ui, line),
        SHOW_IN_FOLDER => pathbar::show_in_folder(ui, &entry.path),
        FAVORITE => set_favorite(ui, &entry.path, !favorite),
        CHOOSE => explorer::choose(ui, Some(&entry.path)),
        REFRESH => explorer::forget(),
        PIN => explorer::add_root(entry.path.clone()),
        UNPIN => explorer::remove_root(line.root.unwrap_or(usize::MAX)),
        _ => {}
    }
    scroll_by(ui, 0);
    refresh();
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
            let hint = RECT { left: padding, top: top + scale(ui, 4), right: edge - padding, bottom: top + 2 * row };
            let tip = "Nenhum favorito. Clique com o botão direito numa aba ou num grupo e escolha Adicionar aos favoritos.";
            text(tip, hint, colors.disabled, DT_LEFT | DT_WORDBREAK);
        }
        // Fundo da linha: a da aba ativa fica destacada, inclusive nos dois lugares em que ela
        // pode aparecer (no grupo e entre os arquivos).
        let background = |rect: &RECT, index: usize, current: bool| {
            if current {
                theme::fill(memory, rect, colors.background);
            } else if hot == Some(Spot::Row(index)) || DRAG.get().is_some_and(|d| d.moving && !d.entry && d.row == index) {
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

    // Pastas fixadas.
    let rows = rows();
    let row = row_height(ui);
    let top = folder_top(ui, &rows) - SCROLL.get();
    let header = RECT { left: 0, top, right: edge, bottom: top + header_height(ui) };
    if matches!(hot, Some(Spot::FolderHeader | Spot::FolderButton)) {
        theme::fill(memory, &header, colors.line);
    }
    // Um traço separa as duas seções.
    theme::fill(memory, &RECT { bottom: top + scale(ui, 1).max(1), ..header }, colors.line);
    let chevron = RECT { left: padding / 2, right: padding / 2 + scale(ui, 20), ..header };
    icon(if explorer::is_collapsed() { "\u{E76C}" } else { "\u{E70D}" }, chevron, colors.bar_text);
    // Botão "Selecionar pasta", com o fundo marcado sob o mouse.
    let choose_button = |band: &RECT, hot: bool| {
        let button = RECT { left: button_left(ui, edge), right: edge - scale(ui, 4), ..*band };
        if hot {
            let inner = RECT { top: band.top + scale(ui, 3), bottom: band.bottom - scale(ui, 3), ..button };
            theme::fill(memory, &inner, colors.background);
        }
        icon("\u{E8B7}", button, colors.bar_text);
        button.left
    };
    let button = choose_button(&header, hot == Some(Spot::FolderButton));
    let roots = explorer::roots();
    let title = if roots.is_empty() { "PASTAS FIXADAS".to_owned() } else { format!("PASTAS FIXADAS ({})", roots.len()) };
    text(&title, RECT { left: chevron.right + scale(ui, 4), right: button, ..header }, colors.bar_text, DT_LEFT | line);
    let mut top = header.bottom;
    if !explorer::is_collapsed() {
        if roots.is_empty() {
            let hint = RECT { left: padding, top: top + scale(ui, 4), right: edge - padding, bottom: top + 2 * row };
            if hot == Some(Spot::FolderHint) {
                theme::fill(memory, &RECT { left: 0, top, right: edge, bottom: top + 2 * row }, colors.line);
            }
            text("Nenhuma pasta fixada. Clique aqui para selecionar uma.", hint, colors.disabled, DT_LEFT | DT_WORDBREAK);
        } else {
            let lines = explorer::lines();
            let active = tabs::with(|tab| tab.path.clone());
            for (index, item) in lines.iter().enumerate() {
                let rect = RECT { left: 0, top, right: edge, bottom: top + row };
                top += row;
                if rect.bottom < 0 || rect.top > client.bottom {
                    continue;
                }
                let current = !item.entry.dir && active.as_deref().is_some_and(|p| session::same_path(p, &item.entry.path));
                if current {
                    theme::fill(memory, &rect, colors.background);
                } else if matches!(hot, Some(Spot::Entry(i) | Spot::EntryButton(i)) if i == index)
                    || DRAG.get().is_some_and(|d| d.moving && d.entry && d.row == index)
                {
                    theme::fill(memory, &rect, colors.line);
                }
                let left = padding / 2 + item.depth as i32 * scale(ui, 12);
                let chevron = RECT { left, right: left + scale(ui, 20), ..rect };
                if item.entry.dir {
                    icon(if item.open { "\u{E70D}" } else { "\u{E76C}" }, chevron, colors.bar_text);
                }
                let mut room = RECT { left: chevron.right + scale(ui, 2), right: edge - padding, ..rect };
                if item.root.is_some() {
                    room.right = choose_button(&rect, hot == Some(Spot::EntryButton(index))) - scale(ui, 2);
                }
                text(&item.entry.name, room, if current { colors.text } else { colors.bar_text }, DT_LEFT | line);
                // Nas pastas fixadas, apagado, o caminho da pasta de cima, para distinguir as de mesmo nome.
                if let Some(parent) = item.root.and(item.entry.path.parent()) {
                    let mut size: SIZE = zeroed();
                    let units: Vec<u16> = item.entry.name.encode_utf16().collect();
                    GetTextExtentPoint32W(memory, units.as_ptr(), units.len() as i32, &mut size);
                    let note = RECT { left: room.left + size.cx + scale(ui, 8), ..room };
                    if note.left < note.right {
                        text(&parent.display().to_string(), note, colors.disabled, DT_LEFT | line | DT_PATH_ELLIPSIS);
                    }
                }
            }
        }
    }
    // Onde a linha arrastada vai cair.
    if let Some(drag) = DRAG.get().filter(|d| d.moving) {
        let row = row_height(ui);
        let thickness = scale(ui, 2);
        let top_of = |index: usize| header_height(ui) + index as i32 * row - SCROLL.get();
        match drop_slot(ui, &rows, drag) {
            Some(Slot { onto: Some(index), .. }) => {
                // Contorno na linha do grupo fechado na lista.
                let (top, left, right) = (top_of(index), padding / 4, edge - padding / 4);
                for side in [
                    RECT { left, top, right, bottom: top + thickness },
                    RECT { left, top: top + row - thickness, right, bottom: top + row },
                    RECT { left, top, right: left + thickness, bottom: top + row },
                    RECT { left: right - thickness, top, right, bottom: top + row },
                ] {
                    theme::fill(memory, &side, colors.text);
                }
            }
            Some(slot) => {
                let y = header_height(ui) + slot.quarter * row / 4 - SCROLL.get();
                let left = if slot.indent { padding / 2 + scale(ui, 20) } else { padding / 2 };
                let mark = RECT { left, top: y - thickness / 2, right: edge - padding / 2, bottom: y - thickness / 2 + thickness };
                theme::fill(memory, &mark, colors.text);
            }
            None => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Grupo 1 aberto com duas abas (a segunda sem arquivo), um grupo fechado, o grupo 2 fechado
    /// na lista e dois arquivos.
    fn sample() -> Vec<Row> {
        let tab = |id, path: Option<&str>| Row::GroupTab { id, group: 1, name: String::new(), color: 0, path: path.map(PathBuf::from) };
        vec![
            Row::Group { id: 1, name: String::new(), color: 0, listed: true, count: 2 },
            tab(10, Some(r"C:\a.txt")),
            tab(11, None),
            Row::Closed { index: 0, name: String::new(), count: 1 },
            Row::Group { id: 2, name: String::new(), color: 0, listed: false, count: 3 },
            Row::File(0),
            Row::File(1),
        ]
    }

    fn targets(slots: &[Slot]) -> Vec<(i32, Target)> {
        slots.iter().map(|s| (s.quarter, s.target)).collect()
    }

    #[test]
    fn groups_only_change_places_with_groups() {
        let rows = sample();
        let expected =
            [(0, Target::GroupAt(0)), (12, Target::GroupAt(1)), (16, Target::GroupAt(2)), (20, Target::GroupAt(3))];
        assert_eq!(targets(&slots(&rows, Some(0))), expected);
        assert_eq!(targets(&slots(&rows, Some(3))), expected);
    }

    #[test]
    fn files_and_tabs_go_into_groups_or_among_the_files() {
        let rows = sample();
        let slots = slots(&rows, Some(5));
        let expected = [
            (4, Target::InGroup { group: 1, at: 0 }),
            (8, Target::InGroup { group: 1, at: 1 }),
            (11, Target::InGroup { group: 1, at: 2 }),
            (18, Target::InGroup { group: 2, at: 3 }),
            (21, Target::Files(0)),
            (24, Target::Files(1)),
            (28, Target::Files(2)),
        ];
        assert_eq!(targets(&slots), expected);
        assert_eq!(slots[3].onto, Some(4));
        assert!(slots[0].indent && !slots[4].indent);
        // Na divisa entre o grupo fechado na lista e os arquivos, ganha o mais perto.
        assert_eq!(nearest(&slots, 20).unwrap().target, Target::Files(0));
        assert_eq!(nearest(&slots, 18).unwrap().target, Target::InGroup { group: 2, at: 3 });
    }

    #[test]
    fn files_from_the_folder_go_where_favorite_files_go() {
        let rows = sample();
        assert_eq!(targets(&slots(&rows, None)), targets(&slots(&rows, Some(5))));
    }

    #[test]
    fn tabs_without_a_file_cannot_become_favorite_files() {
        let rows = sample();
        assert!(slots(&rows, Some(2)).iter().all(|s| !matches!(s.target, Target::Files(_))));
        assert!(slots(&rows, Some(1)).iter().any(|s| matches!(s.target, Target::Files(_))));
    }
}
