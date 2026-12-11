//! Liga a janela ao banco: restaurar, salvar sozinho, configurações e conversa entre janelas.

use super::editor::Font;
use super::theme::{self, Theme};
use super::{explorer, outline, sidebar, tabs};
use super::{wide, Ui, FONT, NUMBERED, WRAPPED, ZOOM};
use crate::store::{Arrangement, SavedGroup, SavedTab, Store};
use std::cell::{Cell, RefCell};
use std::ffi::{OsStr, OsString};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW, WaitForInputIdle, SYNCHRONIZATION_SYNCHRONIZE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const AUTOSAVE_TIMER: usize = 2;
/// Enviada pela própria janela: abrir o `Box<PathBuf>` em lparam.
pub const WM_OPEN_PATH: u32 = WM_APP;
/// Enviada pela própria janela: há algo em `INCOMING`.
pub const WM_RECEIVED: u32 = WM_APP + 5;
/// Tipos de WM_COPYDATA: um caminho (UTF-16) ou uma aba (`SavedTab::to_message`, UTF-8).
const COPY_PATH: usize = 0x424E;
const COPY_TAB: usize = 0x4254;
/// Muda a pasta do banco e isola o app das outras janelas; usado em testes.
const DATA_DIR: &str = "BETTER_NOTEPAD_DATA";

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
    static WINDOW: Cell<i64> = const { Cell::new(0) };
    static LOCK: Cell<HANDLE> = const { Cell::new(null_mut()) };
    static SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static INCOMING: RefCell<Vec<Incoming>> = const { RefCell::new(Vec::new()) };
}

/// Nome da classe da janela e prefixo das travas.
pub fn instance_name() -> String {
    match std::env::var_os(DATA_DIR) {
        None => "BetterNotepad".into(),
        Some(dir) => {
            let mut hasher = DefaultHasher::new();
            dir.hash(&mut hasher);
            format!("BetterNotepad-{:x}", hasher.finish())
        }
    }
}

// Cada janela segura um mutex com seu número; se o processo morre, o Windows o solta.
fn lock_name(window: i64) -> Vec<u16> {
    wide(&format!("Local\\{}-{window}", instance_name()))
}

fn alive(window: i64) -> bool {
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, lock_name(window).as_ptr());
        if handle.is_null() {
            // Sem permissão (janela de administrador) ainda quer dizer que existe.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        CloseHandle(handle);
        true
    }
}

/// Pasta do banco e das imagens das abas sem arquivo.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os(DATA_DIR)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|dir| Path::new(&dir).join("BetterNotepad")))
}

/// Abre o banco. Sem ele o app funciona, só não lembra de nada.
pub fn start() -> Result<(), String> {
    let dir = data_dir().ok_or("LOCALAPPDATA não está definida")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut store = Store::open(&dir.join("data.db")).map_err(|e| e.to_string())?;
    let lock = |id| LOCK.set(unsafe { CreateMutexW(null(), 0, lock_name(id).as_ptr()) });
    let window = store.start_window(lock, alive).map_err(|e| e.to_string())?;
    WINDOW.set(window);
    STORE.set(Some(store));
    Ok(())
}

/// Fecha o banco e deixa a próxima janela herdar as abas.
pub fn stop() {
    STORE.set(None);
    let lock = LOCK.replace(null_mut());
    if !lock.is_null() {
        unsafe { CloseHandle(lock) };
    }
}

/// Base dos números das abas desta janela, para não coincidirem com os de outra.
pub fn first_tab_id() -> i64 {
    WINDOW.get() << 20
}

/// Abas e grupos desta janela, como estavam no banco.
pub fn saved_tabs() -> Result<(Vec<SavedTab>, Vec<SavedGroup>), String> {
    STORE.with_borrow(|store| {
        let Some(store) = store else {
            return Ok((Vec::new(), Vec::new()));
        };
        let window = WINDOW.get();
        Ok((store.tabs(window).map_err(|e| e.to_string())?, store.groups(window).map_err(|e| e.to_string())?))
    })
}

pub fn others_alive() -> bool {
    STORE.with_borrow(|store| store.as_ref().is_some_and(|s| s.others_alive(WINDOW.get(), alive).unwrap_or(false)))
}

pub fn forget_window() {
    STORE.with_borrow_mut(|store| {
        if let Some(store) = store {
            let _ = store.forget_window(WINDOW.get());
        }
    });
}

/// Agenda um salvamento. Textos enormes são gravados com menos frequência.
pub unsafe fn schedule(ui: Ui, text_len: usize) {
    if !SCHEDULED.replace(true) {
        SetTimer(ui.main, AUTOSAVE_TIMER, if text_len > 2_000_000 { 15_000 } else { 2_000 }, None);
    }
}

/// Grava abas e rascunhos. `false` se não deu: aí fechar a janela tem de perguntar.
pub unsafe fn persist(ui: Ui) -> bool {
    KillTimer(ui.main, AUTOSAVE_TIMER);
    SCHEDULED.set(false);
    if STORE.with_borrow(Option::is_none) {
        return false;
    }
    let (changed, arrangement): (Vec<SavedTab>, Arrangement) = tabs::snapshot();
    let saved = STORE.with_borrow_mut(|store| {
        store.as_mut().is_some_and(|s| s.save(WINDOW.get(), &changed, &arrangement).is_ok())
    });
    if saved {
        tabs::mark_persisted();
    }
    saved
}

// ---------- Arquivos recentes ----------

const MAX_RECENT: usize = 10;

/// Do mais novo para o mais antigo. Lidos sempre do banco, que é comum a todas as janelas.
pub fn recent() -> Vec<String> {
    get("recent").map_or_else(Vec::new, |list| list.lines().map(Into::into).collect())
}

pub fn add_recent(path: &Path) {
    // Um caminho que não é Unicode válido não voltaria igual.
    if let Some(path) = path.to_str() {
        set("recent", &with_recent(recent(), path).join("\n"));
    }
}

fn with_recent(mut list: Vec<String>, path: &str) -> Vec<String> {
    list.retain(|other| other.to_lowercase() != path.to_lowercase());
    list.insert(0, path.to_owned());
    list.truncate(MAX_RECENT);
    list
}

pub fn remove_recent(path: &str) {
    let list: Vec<String> = recent().into_iter().filter(|other| other != path).collect();
    set("recent", &list.join("\n"));
}

pub fn clear_recent() {
    set("recent", "");
}

// ---------- Favoritos ----------

/// Na ordem em que foram marcados. Lidos sempre do banco, que é comum a todas as janelas.
pub fn favorites() -> Vec<String> {
    get("favorites").map_or_else(Vec::new, |list| list.lines().map(Into::into).collect())
}

pub fn set_favorite(path: &Path, on: bool) {
    // Um caminho que não é Unicode válido não voltaria igual.
    if let Some(path) = path.to_str() {
        set("favorites", &with_favorite(favorites(), path, on).join("\n"));
    }
}

/// Leva o favorito da posição `from` para `to` (arrastado na barra lateral).
pub fn move_favorite(from: usize, to: usize) {
    set("favorites", &moved(favorites(), from, to).join("\n"));
}

/// A lista com o item de `from` levado para `to`. Posições fora da lista não mudam nada.
pub fn moved<T>(mut list: Vec<T>, from: usize, to: usize) -> Vec<T> {
    if from < list.len() && to < list.len() {
        let item = list.remove(from);
        list.insert(to, item);
    }
    list
}

/// Põe o arquivo nos favoritos na posição `at` (contada na lista de agora), ou o leva para lá.
pub fn set_favorite_at(path: &Path, at: usize) {
    if let Some(path) = path.to_str() {
        set("favorites", &with_favorite_at(favorites(), path, at).join("\n"));
    }
}

fn with_favorite_at(mut list: Vec<String>, path: &str, mut at: usize) -> Vec<String> {
    if let Some(index) = list.iter().position(|other| same_path(Path::new(other), Path::new(path))) {
        list.remove(index);
        if index < at {
            at -= 1;
        }
    }
    list.insert(at.min(list.len()), path.to_owned());
    list
}

fn with_favorite(mut list: Vec<String>, path: &str, on: bool) -> Vec<String> {
    let present = list.iter().any(|other| same_path(Path::new(other), Path::new(path)));
    if on && !present {
        list.push(path.to_owned());
    } else if !on {
        list.retain(|other| !same_path(Path::new(other), Path::new(path)));
    }
    list
}

/// Grupo favorito que foi fechado: volta pela barra lateral, com os mesmos arquivos.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosedGroup {
    pub name: String,
    /// Índice em `theme::GROUP_COLORS`.
    pub color: usize,
    /// Posição entre os grupos favoritos da barra lateral, a mesma que tinha aberto.
    pub rank: i64,
    pub paths: Vec<String>,
}

/// Do mais antigo para o mais novo. Comuns a todas as janelas, como os favoritos.
pub fn closed_groups() -> Vec<ClosedGroup> {
    get("closed_groups").map_or_else(Vec::new, |text| parse_closed(&text))
}

pub fn add_closed_group(group: ClosedGroup) {
    let mut list = closed_groups();
    // Fechar de novo o mesmo grupo não o repete.
    list.retain(|other| other.name != group.name || other.paths != group.paths);
    list.push(group);
    set("closed_groups", &format_closed(&list));
}

/// Muda a posição dos grupos fechados (índice e nova posição) na barra lateral.
pub fn set_closed_ranks(ranks: &[(usize, i64)]) {
    let mut list = closed_groups();
    for &(index, rank) in ranks {
        if let Some(group) = list.get_mut(index) {
            group.rank = rank;
        }
    }
    set("closed_groups", &format_closed(&list));
}

pub fn remove_closed_group(index: usize) {
    let mut list = closed_groups();
    if index < list.len() {
        list.remove(index);
        set("closed_groups", &format_closed(&list));
    }
}

/// Um grupo por linha: nome, cor, posição e caminhos, separados por tabulação. Caminhos do Windows
/// não podem ter tabulação nem quebra de linha; no nome, elas viram espaço.
fn format_closed(list: &[ClosedGroup]) -> String {
    let line = |g: &ClosedGroup| {
        let name = g.name.replace(['\t', '\n', '\r'], " ");
        let fields = [name, g.color.to_string(), g.rank.to_string()];
        fields.into_iter().chain(g.paths.iter().cloned()).collect::<Vec<_>>().join("\t")
    };
    list.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn parse_closed(text: &str) -> Vec<ClosedGroup> {
    let group = |line: &str| {
        let mut parts = line.split('\t').peekable();
        let name = parts.next()?.to_owned();
        let color = parts.next()?.parse().ok()?;
        // A posição veio depois: nas linhas antigas, o terceiro campo já é um caminho, que nunca é um número.
        let rank = parts.peek().and_then(|p| p.parse().ok());
        if rank.is_some() {
            parts.next();
        }
        Some(ClosedGroup { name, color, rank: rank.unwrap_or(0), paths: parts.map(Into::into).collect() })
    };
    text.lines().filter_map(group).collect()
}

/// Caminhos do Windows não diferenciam maiúsculas.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

// ---------- Configurações ----------

fn get(key: &str) -> Option<String> {
    STORE.with_borrow(|store| store.as_ref()?.setting(key))
}

fn set(key: &str, value: &str) {
    STORE.with_borrow(|store| {
        if let Some(store) = store {
            let _ = store.set_setting(key, value);
        }
    });
}

pub fn load_settings() {
    if let Some(zoom) = get("zoom").and_then(|v| v.parse().ok()) {
        ZOOM.set(i32::clamp(zoom, 10, 500));
    }
    WRAPPED.set(get("wrap").as_deref() == Some("1"));
    // Ligados por padrão.
    NUMBERED.set(get("line_numbers").as_deref() != Some("0"));
    if let Some(&theme) = get("theme").and_then(|v| v.parse().ok()).and_then(|i: usize| Theme::ALL.get(i)) {
        theme::set(theme);
    }
    if let Some(font) = get("font").as_deref().and_then(parse_font) {
        FONT.set(font);
    }
    let flag = |key| get(key).map(|v| v == "1");
    sidebar::load_settings(flag("sidebar"), get("sidebar_width").and_then(|v| v.parse().ok()), flag("favorites_collapsed"));
    outline::load_settings(flag("outline"), get("outline_width").and_then(|v| v.parse().ok()));
    explorer::load_settings(get("folders"), get("folder"), flag("folder_collapsed"), get("folder_open"), get("folders_shut"));
}

/// Pastas fixadas no banco, uma por linha. `None` sem banco ou se nunca foram gravadas.
pub fn pinned_folders() -> Option<String> {
    get("folders")
}

pub fn save_pinned_folders(folders: &str) {
    set("folders", folders);
}

// ---------- Aviso de versão nova ----------
// Gravados na hora, e não em save_settings: são comuns a todas as janelas, e a última a fechar
// apagaria o que outra gravou.

/// Ligado por padrão.
pub fn update_check_enabled() -> bool {
    get("update_check").as_deref() != Some("0")
}

pub fn set_update_check_enabled(on: bool) {
    set("update_check", if on { "1" } else { "0" });
}

/// Quando foi a última consulta, em segundos desde 1970.
pub fn last_update_check() -> Option<u64> {
    get("update_checked")?.parse().ok()
}

/// A última versão publicada, segundo a última consulta.
pub fn latest_version() -> Option<String> {
    get("update_latest")
}

pub fn save_update_check(at: u64, latest: &str) {
    set("update_checked", &at.to_string());
    set("update_latest", latest);
}

pub fn save_settings() {
    set("zoom", &ZOOM.get().to_string());
    set("wrap", if WRAPPED.get() { "1" } else { "0" });
    set("line_numbers", if NUMBERED.get() { "1" } else { "0" });
    let theme = Theme::ALL.iter().position(|&t| t == theme::current()).unwrap_or(0);
    set("theme", &theme.to_string());
    set("font", &format_font(&FONT.get()));
    let (shown, width, collapsed) = sidebar::settings();
    set("sidebar", if shown { "1" } else { "0" });
    set("sidebar_width", &width.to_string());
    set("favorites_collapsed", if collapsed { "1" } else { "0" });
    let (shown, width) = outline::settings();
    set("outline", if shown { "1" } else { "0" });
    set("outline_width", &width.to_string());
    // As pastas fixadas não: são gravadas quando mudam, como os favoritos. Gravadas aqui, a última
    // janela a fechar apagaria as fixadas nas outras.
    let (collapsed, open, shut) = explorer::settings();
    set("folders_shut", &shut);
    set("folder_collapsed", if collapsed { "1" } else { "0" });
    set("folder_open", &open);
}

fn format_font(font: &Font) -> String {
    let log = &font.log;
    let len = log.lfFaceName.iter().position(|&u| u == 0).unwrap_or(32);
    let face = String::from_utf16_lossy(&log.lfFaceName[..len]);
    format!("{}|{}|{}|{}|{face}", font.decipoints, log.lfWeight, log.lfItalic, log.lfCharSet)
}

fn parse_font(text: &str) -> Option<Font> {
    let mut parts = text.splitn(5, '|');
    let mut font = Font { decipoints: parts.next()?.parse().ok()?, ..Font::default() };
    font.log.lfWeight = parts.next()?.parse().ok()?;
    font.log.lfItalic = parts.next()?.parse().ok()?;
    font.log.lfCharSet = parts.next()?.parse().ok()?;
    font.log.lfFaceName = [0; 32];
    for (slot, unit) in font.log.lfFaceName[..31].iter_mut().zip(parts.next()?.encode_utf16()) {
        *slot = unit;
    }
    (font.decipoints > 0).then_some(font)
}

/// Posição da janela ao fechar e se estava maximizada, caso ainda caiba em algum monitor.
pub unsafe fn window_rect() -> Option<(RECT, bool)> {
    let saved = get("window")?;
    let values: Vec<i32> = saved.split(' ').filter_map(|v| v.parse().ok()).collect();
    let &[left, top, right, bottom, maximized] = &values[..] else {
        return None;
    };
    let rect = RECT { left, top, right, bottom };
    let visible = right - left > 100 && bottom - top > 100 && !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_null();
    visible.then_some((rect, maximized != 0))
}

pub unsafe fn save_window_rect(ui: Ui) {
    let mut placement: WINDOWPLACEMENT = zeroed();
    placement.length = size_of::<WINDOWPLACEMENT>() as u32;
    GetWindowPlacement(ui.main, &mut placement);
    let maximized = IsZoomed(ui.main) != 0 || (IsIconic(ui.main) != 0 && placement.flags & WPF_RESTORETOMAXIMIZED != 0);
    let mut rect = placement.rcNormalPosition;
    if !maximized && IsIconic(ui.main) == 0 {
        GetWindowRect(ui.main, &mut rect);
    }
    set("window", &format!("{} {} {} {} {}", rect.left, rect.top, rect.right, rect.bottom, maximized as i32));
}

// ---------- Conversa entre janelas ----------

/// O que outra janela (ou outro processo) entregou a esta, à espera de a janela estar livre.
enum Incoming {
    Path(PathBuf),
    Tab(SavedTab),
}

/// Resposta a uma aba enviada.
#[derive(Clone, Copy, PartialEq)]
pub enum Delivery {
    Done,
    /// A outra janela tem um diálogo aberto.
    Busy,
    /// O arquivo já está aberto lá, e a aba tem alterações não salvas.
    AlreadyOpen,
    /// Não respondeu, ou não existe mais.
    Failed,
}

const BUSY: isize = 2;
const ALREADY_OPEN: isize = 3;

/// Pede à janela usada por último que abra o arquivo. `false` se não houver ou ela não puder.
pub unsafe fn forward(path: &Path) -> bool {
    let window = FindWindowW(wide(&instance_name()).as_ptr(), null());
    if window.is_null() {
        return false;
    }
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    let bytes = std::slice::from_raw_parts(units.as_ptr() as *const u8, units.len() * 2);
    deliver(window, COPY_PATH, bytes) == Some(1)
}

/// Manda a aba para a janela `window`, que a abre e vem para a frente.
pub unsafe fn send_tab(window: HWND, tab: &SavedTab) -> Delivery {
    match deliver(window, COPY_TAB, tab.to_message().as_bytes()) {
        Some(1) => Delivery::Done,
        Some(BUSY) => Delivery::Busy,
        Some(ALREADY_OPEN) => Delivery::AlreadyOpen,
        _ => Delivery::Failed,
    }
}

/// Entrega os bytes por WM_COPYDATA e devolve a resposta, se houve.
unsafe fn deliver(window: HWND, kind: usize, bytes: &[u8]) -> Option<isize> {
    let mut process = 0;
    GetWindowThreadProcessId(window, &mut process);
    // Para a outra janela poder vir para a frente.
    AllowSetForegroundWindow(process);
    let data = COPYDATASTRUCT { dwData: kind, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
    let mut answer = 0;
    let sent = SendMessageTimeoutW(window, WM_COPYDATA, 0, &raw const data as isize, SMTO_ABORTIFHUNG, 5000, &mut answer);
    (sent != 0).then_some(answer as isize)
}

/// Responde logo e abre depois, para não prender o outro processo. Com um diálogo aberto, trocar de
/// aba confundiria a operação em andamento: o arquivo espera o diálogo fechar (`WM_ENABLE`), e a aba
/// é recusada, para não ficar só na memória desta janela enquanto a outra já a esqueceu.
pub unsafe fn receive(ui: Ui, lparam: LPARAM) -> isize {
    let data = &*(lparam as *const COPYDATASTRUCT);
    if data.lpData.is_null() {
        return 0;
    }
    let bytes = std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
    let free = IsWindowEnabled(ui.main) != 0;
    let incoming = match data.dwData {
        COPY_PATH => {
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
            Incoming::Path(PathBuf::from(OsString::from_wide(&units)))
        }
        COPY_TAB if !free => return BUSY,
        COPY_TAB => match std::str::from_utf8(bytes).ok().and_then(SavedTab::from_message) {
            Some(tab) if tab.content.is_some() && tab.path.as_deref().is_some_and(|p| tabs::is_open(Path::new(p))) => {
                return ALREADY_OPEN;
            }
            Some(tab) => Incoming::Tab(tab),
            None => return 0,
        },
        _ => return 0,
    };
    INCOMING.with_borrow_mut(|queue| queue.push(incoming));
    if free {
        PostMessageW(ui.main, WM_RECEIVED, 0, 0);
    }
    1
}

/// Abre o que chegou de outras janelas, se nenhum diálogo estiver aberto.
pub unsafe fn open_received(ui: Ui) {
    if IsWindowEnabled(ui.main) == 0 {
        return;
    }
    let received = INCOMING.with_borrow_mut(std::mem::take);
    if received.is_empty() {
        return;
    }
    if IsIconic(ui.main) != 0 {
        ShowWindow(ui.main, SW_RESTORE);
    }
    SetForegroundWindow(ui.main);
    for incoming in received {
        match incoming {
            Incoming::Path(path) => tabs::open_path(ui, &path),
            Incoming::Tab(tab) => tabs::adopt(ui, tab),
        }
    }
}

/// Janela principal do app, inclusive de outro processo.
pub unsafe fn is_app_window(window: HWND) -> bool {
    let mut name = [0u16; 64];
    let len = GetClassNameW(window, name.as_mut_ptr(), name.len() as i32);
    len > 0 && String::from_utf16_lossy(&name[..len as usize]) == instance_name()
}

/// As outras janelas do app à mostra, com o título de cada uma, da mais recente para a mais antiga.
pub unsafe fn other_windows(ui: Ui) -> Vec<(HWND, String)> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> windows_sys::core::BOOL {
        let list = &mut *(list as *mut Vec<HWND>);
        if is_app_window(window) && IsWindowVisible(window) != 0 {
            list.push(window);
        }
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    EnumWindows(Some(each), &raw mut windows as LPARAM);
    windows
        .into_iter()
        .filter(|&w| w != ui.main)
        .map(|window| (window, window_title(window)))
        .collect()
}

/// Título de outra janela do app, sem o nome do app: o nome da aba ativa dela.
pub unsafe fn window_title(window: HWND) -> String {
    let mut title = [0u16; 260];
    let len = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
    let title = String::from_utf16_lossy(&title[..len]);
    title.strip_suffix(" - Better Notepad").map(str::to_owned).unwrap_or(title)
}

/// Abre outra janela e espera ela ficar pronta para receber uma aba.
pub unsafe fn new_window() -> std::io::Result<HWND> {
    use std::os::windows::io::AsRawHandle;
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> windows_sys::core::BOOL {
        let found = &mut *(found as *mut (u32, HWND));
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if process == found.0 && is_app_window(window) {
            found.1 = window;
            return 0;
        }
        1
    }
    let child = std::process::Command::new(std::env::current_exe()?).spawn()?;
    WaitForInputIdle(child.as_raw_handle() as HANDLE, 10_000);
    // A janela pode aparecer um pouco depois do primeiro momento ocioso do processo.
    for _ in 0..50 {
        let mut found: (u32, HWND) = (child.id(), null_mut());
        EnumWindows(Some(each), &raw mut found as LPARAM);
        if !found.1.is_null() && IsWindowEnabled(found.1) != 0 && IsWindowVisible(found.1) != 0 {
            return Ok(found.1);
        }
        windows_sys::Win32::System::Threading::Sleep(100);
    }
    Err(std::io::Error::other("a janela nova não respondeu"))
}

pub fn absolute(arg: &OsStr) -> PathBuf {
    std::path::absolute(arg).unwrap_or_else(|_| arg.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_keeps_the_other_items_in_order() {
        assert_eq!(moved(vec![1, 2, 3, 4], 0, 2), [2, 3, 1, 4]);
        assert_eq!(moved(vec![1, 2, 3, 4], 3, 0), [4, 1, 2, 3]);
        assert_eq!(moved(vec![1, 2, 3], 1, 1), [1, 2, 3]);
        assert_eq!(moved(vec![1, 2, 3], 5, 0), [1, 2, 3]);
    }

    #[test]
    fn closed_groups_round_trip() {
        let list = vec![
            ClosedGroup { name: "Trabalho\tcasa".into(), color: 3, rank: 7, paths: vec!["C:\\a b.txt".into(), "D:\\c.md".into()] },
            ClosedGroup { name: String::new(), color: 0, rank: -1, paths: vec!["C:\\x.txt".into()] },
        ];
        let back = parse_closed(&format_closed(&list));
        assert_eq!(back[0].name, "Trabalho casa");
        assert_eq!(back[0].paths, list[0].paths);
        assert_eq!(back[1], list[1]);
        assert!(parse_closed("").is_empty());
        // Linha gravada antes de existir a posição.
        let old = parse_closed("Velho\t2\tC:\\a.txt");
        assert_eq!(old, [ClosedGroup { name: "Velho".into(), color: 2, rank: 0, paths: vec!["C:\\a.txt".into()] }]);
    }

    #[test]
    fn favorite_can_be_put_at_a_position() {
        let list: Vec<String> = ["a", "b", "c"].map(Into::into).to_vec();
        assert_eq!(with_favorite_at(list.clone(), "x", 1), ["a", "x", "b", "c"]);
        assert_eq!(with_favorite_at(list.clone(), "x", 9), ["a", "b", "c", "x"]);
        // Já favorito: muda de lugar. A posição é contada antes de tirá-lo.
        assert_eq!(with_favorite_at(list.clone(), "A", 3), ["b", "c", "A"]);
        assert_eq!(with_favorite_at(list, "c", 0), ["c", "a", "b"]);
    }

    #[test]
    fn favorites_keep_their_order_and_ignore_case() {
        let list = with_favorite(Vec::new(), "C:\\a.txt", true);
        let list = with_favorite(list, "C:\\b.md", true);
        assert_eq!(with_favorite(list.clone(), "c:\\A.TXT", true), list);
        assert_eq!(with_favorite(list.clone(), "c:\\A.TXT", false), ["C:\\b.md"]);
        assert_eq!(with_favorite(list.clone(), "C:\\c.txt", false), list);
    }

    #[test]
    fn recent_files_move_to_the_top_without_repeating() {
        let list = with_recent(vec!["C:\\a.txt".into(), "C:\\b.txt".into()], "c:\\B.TXT");
        assert_eq!(list, ["c:\\B.TXT", "C:\\a.txt"]);
        let full = (0..MAX_RECENT).map(|n| n.to_string()).collect();
        assert_eq!(with_recent(full, "novo").len(), MAX_RECENT);
    }

    #[test]
    fn font_round_trips() {
        let mut font = Font { decipoints: 145, ..Font::default() };
        font.log.lfItalic = 255;
        let text = format_font(&font);
        assert_eq!(text, "145|400|255|1|Consolas");
        assert_eq!(format_font(&parse_font(&text).unwrap()), text);
        assert!(parse_font("lixo").is_none());
    }
}
