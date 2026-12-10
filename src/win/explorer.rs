//! Pastas fixadas na barra lateral, abaixo dos favoritos, como o Explorer do VS Code com várias
//! pastas: cada pasta escolhida pelo usuário é uma raiz da árvore. Só as pastas abertas são lidas,
//! uma vez, e a leitura é guardada até a janela voltar a ser ativada ou o usuário pedir para
//! atualizar.

use super::{session, sidebar, tabs, wide, Ui};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::core::{GUID, HRESULT, PWSTR};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::UI::Shell::SHCreateItemFromParsingName;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;

/// Um item de uma pasta.
#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
}

/// Linha da árvore, já com o recuo.
pub struct Line {
    pub entry: Entry,
    /// 0 para as pastas fixadas, 1 para os itens delas, e assim por diante.
    pub depth: usize,
    /// Pasta aberta (só vale para pastas).
    pub open: bool,
    /// Índice em `roots()`, nas linhas das pastas fixadas.
    pub root: Option<usize>,
}

thread_local! {
    /// Pastas fixadas, na ordem em que foram escolhidas.
    static ROOTS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// Seção recolhida.
    static COLLAPSED: Cell<bool> = const { Cell::new(false) };
    /// Subpastas abertas na árvore.
    static OPEN: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    /// Pastas fixadas fechadas. À parte das subpastas, porque uma pasta pode estar fixada e também
    /// dentro de outra fixada, e abrir uma não deve abrir a outra.
    static SHUT: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    /// Conteúdo já lido de cada pasta.
    static CACHE: RefCell<HashMap<PathBuf, Vec<Entry>>> = RefCell::new(HashMap::new());
}

// ---------- Estado lembrado ----------

fn join(set: &HashSet<PathBuf>) -> String {
    let mut list: Vec<String> = set.iter().map(|p| p.display().to_string()).collect();
    list.sort();
    list.join("\n")
}

fn paths(text: Option<String>) -> Vec<PathBuf> {
    text.unwrap_or_default().lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// Configurações guardadas no banco ao fechar a janela: seção recolhida, subpastas abertas e pastas
/// fixadas fechadas, as listas com uma pasta por linha. As pastas fixadas são gravadas quando
/// mudam, em `save_roots`.
pub fn settings() -> (bool, String, String) {
    (COLLAPSED.get(), OPEN.with_borrow(join), SHUT.with_borrow(join))
}

/// `legacy`: a pasta única da primeira versão (configuração `folder`), usada se não houver lista.
pub fn load_settings(roots: Option<String>, legacy: Option<String>, collapsed: Option<bool>, open: Option<String>, shut: Option<String>) {
    ROOTS.set(if roots.is_some() { paths(roots) } else { paths(legacy) });
    COLLAPSED.set(collapsed.unwrap_or(false));
    OPEN.set(paths(open).into_iter().collect());
    SHUT.set(paths(shut).into_iter().collect());
}

/// Cada janela é um processo: as pastas fixadas vão para o banco assim que mudam, para valerem nas
/// outras janelas e não serem apagadas quando outra janela fechar.
fn save_roots() {
    let text = ROOTS.with_borrow(|roots| roots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
    session::save_pinned_folders(&text);
}

/// Relê as pastas fixadas, que outra janela pode ter mudado. Sem banco, fica como está.
pub fn reload_roots() {
    if let Some(text) = session::pinned_folders() {
        ROOTS.set(paths(Some(text)));
    }
}

pub fn roots() -> Vec<PathBuf> {
    ROOTS.with_borrow(Clone::clone)
}

pub fn is_collapsed() -> bool {
    COLLAPSED.get()
}

pub fn toggle_collapsed() {
    COLLAPSED.set(!COLLAPSED.get());
}

/// Fixa a pasta, já aberta. Se já estava fixada, só a abre.
pub fn add_root(folder: PathBuf) {
    reload_roots();
    ROOTS.with_borrow_mut(|roots| {
        if !roots.iter().any(|r| session::same_path(r, &folder)) {
            roots.push(folder.clone());
        }
    });
    save_roots();
    let folder = ROOTS.with_borrow(|roots| roots.iter().find(|r| session::same_path(r, &folder)).cloned()).unwrap_or(folder);
    SHUT.with_borrow_mut(|shut| shut.remove(&folder));
    CACHE.with_borrow_mut(|cache| cache.remove(&folder));
    COLLAPSED.set(false);
}

/// Desafixa a pasta, esquecendo as subpastas abertas dela que não estão em outra fixada.
pub fn remove_root(index: usize) {
    let Some(removed) = ROOTS.with_borrow_mut(|roots| (index < roots.len()).then(|| roots.remove(index))) else {
        return;
    };
    save_roots();
    let roots = roots();
    OPEN.with_borrow_mut(|open| open.retain(|p| !p.starts_with(&removed) || roots.iter().any(|r| p.starts_with(r))));
    SHUT.with_borrow_mut(|shut| shut.remove(&removed));
}

// ---------- Árvore ----------

/// Esquece o que foi lido: a árvore é relida quando for desenhada de novo.
pub fn forget() {
    CACHE.with_borrow_mut(HashMap::clear);
}

/// Esquece o que foi lido das pastas locais. As de rede não são relidas sozinhas, porque uma fora
/// do ar congelaria a janela.
pub fn forget_local() {
    CACHE.with_borrow_mut(|cache| cache.retain(|dir, _| dir.to_string_lossy().starts_with("\\\\")));
}

/// Lê uma pasta: pastas primeiro, depois arquivos, em ordem alfabética sem diferenciar maiúsculas.
/// Ficam de fora os itens ocultos ou do sistema e a pasta `.git`.
fn read(dir: &Path) -> Vec<Entry> {
    let Ok(items) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = items
        .filter_map(Result::ok)
        .filter_map(|item| {
            // No Windows, os dados vêm da própria listagem, sem consultar cada arquivo.
            let meta = item.metadata().ok()?;
            let name = item.file_name().to_string_lossy().into_owned();
            visible(&name, meta.file_attributes()).then(|| Entry { path: item.path(), name, dir: meta.is_dir() })
        })
        .collect();
    sort(&mut entries);
    entries
}

fn visible(name: &str, attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) == 0 && !name.eq_ignore_ascii_case(".git")
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase()));
}

fn children(dir: &Path) -> Vec<Entry> {
    CACHE.with_borrow_mut(|cache| cache.entry(dir.to_path_buf()).or_insert_with(|| read(dir)).clone())
}

/// Nome mostrado de uma pasta fixada (a unidade, como `C:\`, não tem nome).
fn root_name(root: &Path) -> String {
    root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// As linhas da árvore: cada pasta fixada e, se aberta, o que há nela, entrando só nas pastas
/// abertas.
pub fn lines() -> Vec<Line> {
    if COLLAPSED.get() {
        return Vec::new();
    }
    let open = OPEN.with_borrow(Clone::clone);
    let shut = SHUT.with_borrow(Clone::clone);
    let mut lines = Vec::new();
    build(&roots(), &open, &shut, &mut |dir| children(dir), &mut lines);
    lines
}

fn build(
    roots: &[PathBuf],
    open: &HashSet<PathBuf>,
    shut: &HashSet<PathBuf>,
    list: &mut dyn FnMut(&Path) -> Vec<Entry>,
    lines: &mut Vec<Line>,
) {
    for (index, root) in roots.iter().enumerate() {
        let expanded = !shut.contains(root);
        let entry = Entry { path: root.clone(), name: root_name(root), dir: true };
        lines.push(Line { entry, depth: 0, open: expanded, root: Some(index) });
        if expanded {
            walk(root, 1, open, list, lines);
        }
    }
}

fn walk(dir: &Path, depth: usize, open: &HashSet<PathBuf>, list: &mut dyn FnMut(&Path) -> Vec<Entry>, lines: &mut Vec<Line>) {
    for entry in list(dir) {
        let expanded = entry.dir && open.contains(&entry.path);
        let path = entry.path.clone();
        lines.push(Line { entry, depth, open: expanded, root: None });
        if expanded {
            walk(&path, depth + 1, open, list, lines);
        }
    }
}

/// Abre ou fecha uma pasta da árvore (`root`: uma pasta fixada). Ao abrir, ela é relida.
pub fn toggle(dir: &Path, root: bool) {
    if root {
        let opened = SHUT.with_borrow_mut(|shut| shut.remove(dir) || !shut.insert(dir.to_path_buf()));
        if opened {
            CACHE.with_borrow_mut(|cache| cache.remove(dir));
        }
        return;
    }
    let opened = OPEN.with_borrow_mut(|open| {
        if open.remove(dir) {
            false
        } else {
            open.insert(dir.to_path_buf());
            true
        }
    });
    if opened {
        CACHE.with_borrow_mut(|cache| cache.remove(dir));
    }
}

// ---------- Selecionar pasta ou arquivo ----------
//
// O diálogo do Windows escolhe arquivos ou pastas, nunca os dois. Por isso é o de abrir arquivo,
// com um botão a mais, "Selecionar pasta", que fecha o diálogo com a pasta selecionada na lista
// (ou, sem uma, a pasta em que ele está). Para saber do clique, o app entrega ao diálogo um objeto
// COM com as tabelas de métodos montadas à mão (`Sink`), porque o `windows-sys` não traz
// interfaces COM.

const CLSID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const IID_FILE_DIALOG_CUSTOMIZE: GUID = GUID::from_u128(0xe6fdd21a_163f_4975_9c8c_a69f1ba37034);
const IID_FILE_DIALOG_EVENTS: GUID = GUID::from_u128(0x973510db_7d7f_452b_8975_74a85828d354);
const IID_FILE_DIALOG_CONTROL_EVENTS: GUID = GUID::from_u128(0x36116642_d713_4b97_9b83_7484a9d00433);
const IID_UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const FOS_FORCEFILESYSTEM: u32 = 0x40;
const FOS_PATHMUSTEXIST: u32 = 0x800;
const FOS_FILEMUSTEXIST: u32 = 0x1000;
const SIGDN_FILESYSPATH: i32 = 0x8005_8000_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as HRESULT;
const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as HRESULT;
/// HRESULT de ERROR_CANCELLED: o diálogo fechado pelo botão devolve isso em Show.
const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
const FOLDER_BUTTON: u32 = 1;

// Índices nas tabelas de métodos.
const RELEASE: usize = 2;
const SHOW: usize = 3;
const SET_FILE_TYPES: usize = 4;
const ADVISE: usize = 7;
const UNADVISE: usize = 8;
const SET_OPTIONS: usize = 9;
const GET_OPTIONS: usize = 10;
const SET_FOLDER: usize = 12;
const GET_FOLDER: usize = 13;
const GET_CURRENT_SELECTION: usize = 14;
const SET_TITLE: usize = 17;
const GET_RESULT: usize = 20;
const CLOSE: usize = 23;
const ADD_PUSH_BUTTON: usize = 5; // IFileDialogCustomize
const MAKE_PROMINENT: usize = 28; // IFileDialogCustomize
const GET_DISPLAY_NAME: usize = 5; // IShellItem

/// Método `index` da tabela de um objeto COM.
unsafe fn method<F: Copy>(object: *mut c_void, index: usize) -> F {
    let table = *(object as *const *const usize);
    std::mem::transmute_copy(&*table.add(index))
}

unsafe fn release(object: *mut c_void) {
    method::<unsafe extern "system" fn(*mut c_void) -> u32>(object, RELEASE)(object);
}

type Call2 = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;

/// Caminho de um IShellItem, se for do sistema de arquivos.
unsafe fn item_path(item: *mut c_void) -> Option<PathBuf> {
    let mut name: PWSTR = null_mut();
    let get = method::<unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT>(item, GET_DISPLAY_NAME);
    if get(item, SIGDN_FILESYSPATH, &mut name) < 0 || name.is_null() {
        return None;
    }
    let len = (0..).take_while(|&i| *name.add(i) != 0).count();
    let path = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(name, len)));
    CoTaskMemFree(name as *const c_void);
    Some(path)
}

/// Pega um IShellItem pelo método `index` do diálogo e devolve o caminho dele.
unsafe fn dialog_item(dialog: *mut c_void, index: usize) -> Option<PathBuf> {
    let mut item: *mut c_void = null_mut();
    if method::<unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT>(dialog, index)(dialog, &mut item) < 0 || item.is_null() {
        return None;
    }
    let path = item_path(item);
    release(item);
    path
}

/// Objeto entregue ao diálogo: duas interfaces (IFileDialogEvents e IFileDialogControlEvents),
/// uma tabela cada, lado a lado. Vive na pilha de `pick`, que o desliga antes de sair; por isso a
/// contagem de referências é fictícia.
#[repr(C)]
struct Sink {
    events: *const EventsTable,
    controls: *const ControlsTable,
    dialog: *mut c_void,
    folder: Option<PathBuf>,
}

type Qi = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type Count = unsafe extern "system" fn(*mut c_void) -> u32;
type WithItem = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT;
type WithAnswer = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut i32) -> HRESULT;
type WithId = unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> HRESULT;
type WithIdAndValue = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32) -> HRESULT;

#[repr(C)]
struct EventsTable {
    query: Qi,
    add_ref: Count,
    release: Count,
    file_ok: Call2,
    folder_changing: WithItem,
    folder_change: Call2,
    selection_change: Call2,
    share_violation: WithAnswer,
    type_change: Call2,
    overwrite: WithAnswer,
}

#[repr(C)]
struct ControlsTable {
    query: Qi,
    add_ref: Count,
    release: Count,
    item_selected: WithIdAndValue,
    button_clicked: WithId,
    check_toggled: WithIdAndValue,
    control_activating: WithId,
}

static EVENTS: EventsTable = EventsTable {
    query: sink_query,
    add_ref: sink_count,
    release: sink_count,
    file_ok: ignore,
    folder_changing: ignore_item,
    folder_change: ignore,
    selection_change: ignore,
    share_violation: no_answer,
    type_change: ignore,
    overwrite: no_answer,
};

static CONTROLS: ControlsTable = ControlsTable {
    query: controls_query,
    add_ref: sink_count,
    release: sink_count,
    item_selected: ignore_value,
    button_clicked,
    check_toggled: ignore_value,
    control_activating: ignore_id,
};

unsafe extern "system" fn sink_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let sink = this as *mut Sink;
    let iid = &*iid;
    let same = |a: &GUID, b: &GUID| a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4;
    *out = if same(iid, &IID_UNKNOWN) || same(iid, &IID_FILE_DIALOG_EVENTS) {
        (&raw mut (*sink).events) as *mut c_void
    } else if same(iid, &IID_FILE_DIALOG_CONTROL_EVENTS) {
        (&raw mut (*sink).controls) as *mut c_void
    } else {
        null_mut()
    };
    if (*out).is_null() {
        E_NOINTERFACE
    } else {
        0
    }
}

/// A segunda interface fica logo depois da primeira, no mesmo objeto.
unsafe fn sink_of_controls(this: *mut c_void) -> *mut Sink {
    (this as *mut *const EventsTable).sub(1) as *mut Sink
}

unsafe extern "system" fn controls_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    sink_query(sink_of_controls(this) as *mut c_void, iid, out)
}

unsafe extern "system" fn sink_count(_: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn ignore(_: *mut c_void, _: *mut c_void) -> HRESULT {
    0
}

unsafe extern "system" fn ignore_item(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> HRESULT {
    0
}

unsafe extern "system" fn no_answer(_: *mut c_void, _: *mut c_void, _: *mut c_void, _: *mut i32) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn ignore_id(_: *mut c_void, _: *mut c_void, _: u32) -> HRESULT {
    0
}

unsafe extern "system" fn ignore_value(_: *mut c_void, _: *mut c_void, _: u32, _: u32) -> HRESULT {
    0
}

/// "Selecionar pasta": a pasta selecionada na lista, ou a pasta em que o diálogo está.
unsafe extern "system" fn button_clicked(this: *mut c_void, _: *mut c_void, id: u32) -> HRESULT {
    let sink = sink_of_controls(this);
    if id != FOLDER_BUTTON {
        return 0;
    }
    let dialog = (*sink).dialog;
    let selected = dialog_item(dialog, GET_CURRENT_SELECTION).filter(|p| p.is_dir());
    if let Some(folder) = selected.or_else(|| dialog_item(dialog, GET_FOLDER)) {
        (*sink).folder = Some(folder);
        method::<unsafe extern "system" fn(*mut c_void, HRESULT) -> HRESULT>(dialog, CLOSE)(dialog, CANCELLED);
    }
    0
}

/// O que foi escolhido no diálogo.
pub enum Picked {
    Folder(PathBuf),
    File(PathBuf),
}

#[repr(C)]
struct FilterSpec {
    name: *const u16,
    spec: *const u16,
}

/// Diálogo de selecionar pasta ou arquivo, começando em `start`.
unsafe fn pick(ui: Ui, start: Option<&Path>) -> Option<Picked> {
    let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
    let mut dialog: *mut c_void = null_mut();
    let mut picked = None;
    if CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, null_mut(), CLSCTX_INPROC_SERVER, &IID_FILE_OPEN_DIALOG, &mut dialog) >= 0 {
        let mut options = 0u32;
        method::<unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT>(dialog, GET_OPTIONS)(dialog, &mut options);
        let options = options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST;
        method::<unsafe extern "system" fn(*mut c_void, u32) -> HRESULT>(dialog, SET_OPTIONS)(dialog, options);
        let title = wide("Selecionar pasta ou arquivo");
        method::<unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT>(dialog, SET_TITLE)(dialog, title.as_ptr());
        // Os mesmos tipos do Abrir do app.
        let names = [wide("Texto e Markdown (*.txt; *.md)"), wide("Todos os arquivos (*.*)")];
        let specs = [wide("*.txt;*.md;*.markdown"), wide("*.*")];
        let filters: Vec<FilterSpec> = names.iter().zip(&specs).map(|(n, s)| FilterSpec { name: n.as_ptr(), spec: s.as_ptr() }).collect();
        let set_types = method::<unsafe extern "system" fn(*mut c_void, u32, *const FilterSpec) -> HRESULT>(dialog, SET_FILE_TYPES);
        set_types(dialog, filters.len() as u32, filters.as_ptr());
        if let Some(start) = start.filter(|s| s.is_dir()) {
            let mut item: *mut c_void = null_mut();
            if SHCreateItemFromParsingName(wide(&start.display().to_string()).as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item) >= 0 {
                method::<Call2>(dialog, SET_FOLDER)(dialog, item);
                release(item);
            }
        }
        // O botão "Selecionar pasta", ao lado de Abrir.
        let mut customize: *mut c_void = null_mut();
        let query = method::<Qi>(dialog, 0);
        if query(dialog, &IID_FILE_DIALOG_CUSTOMIZE, &mut customize) >= 0 {
            let label = wide("Selecionar pasta");
            method::<unsafe extern "system" fn(*mut c_void, u32, *const u16) -> HRESULT>(customize, ADD_PUSH_BUTTON)(customize, FOLDER_BUTTON, label.as_ptr());
            method::<unsafe extern "system" fn(*mut c_void, u32) -> HRESULT>(customize, MAKE_PROMINENT)(customize, FOLDER_BUTTON);
            release(customize);
        }
        let mut sink = Sink { events: &EVENTS, controls: &CONTROLS, dialog, folder: None };
        let mut cookie = 0u32;
        let advise = method::<unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT>(dialog, ADVISE);
        let advised = advise(dialog, (&raw mut sink) as *mut c_void, &mut cookie) >= 0;
        let shown = method::<Call2>(dialog, SHOW)(dialog, ui.main);
        if let Some(folder) = sink.folder.take() {
            picked = Some(Picked::Folder(folder));
        } else if shown >= 0 {
            picked = dialog_item(dialog, GET_RESULT).map(Picked::File);
        }
        if advised {
            method::<unsafe extern "system" fn(*mut c_void, u32) -> HRESULT>(dialog, UNADVISE)(dialog, cookie);
        }
        release(dialog);
    }
    if initialized {
        CoUninitialize();
    }
    picked
}

/// "Selecionar pasta": a pasta escolhida vira mais uma fixada; o arquivo abre numa aba. O diálogo
/// começa em `start` (a pasta do botão) ou, sem ela, na pasta do arquivo da aba ativa.
pub unsafe fn choose(ui: Ui, start: Option<&Path>) {
    let start = start.map(Path::to_path_buf).or_else(|| tabs::with(|tab| tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf)));
    match pick(ui, start.as_deref()) {
        Some(Picked::Folder(folder)) => {
            add_root(folder);
            if !sidebar::is_shown() {
                sidebar::toggle(ui);
            }
            sidebar::refresh();
        }
        Some(Picked::File(file)) => {
            tabs::open_path(ui, &file);
            SetFocus(ui.view());
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> Entry {
        Entry { path: PathBuf::from(format!(r"C:\r\{name}")), name: name.to_owned(), dir }
    }

    #[test]
    fn folders_come_first_in_alphabetical_order() {
        let mut list = vec![entry("b.txt", false), entry("Zeta", true), entry("A.md", false), entry("alfa", true)];
        sort(&mut list);
        let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alfa", "Zeta", "A.md", "b.txt"]);
    }

    #[test]
    fn hidden_items_and_git_are_left_out() {
        assert!(visible(".gitignore", 0));
        assert!(!visible(".git", 0));
        assert!(!visible("desktop.ini", FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM));
    }

    #[test]
    fn each_pinned_folder_is_a_root_and_only_open_folders_are_walked() {
        // `C:\r\src` também está fixada, mas fechada: dentro de `C:\r` continua aberta.
        let open: HashSet<PathBuf> = [PathBuf::from(r"C:\r\src")].into();
        let shut: HashSet<PathBuf> = [PathBuf::from(r"C:\r\src"), PathBuf::from(r"D:\")].into();
        let mut list = |dir: &Path| match dir.to_str().unwrap() {
            r"C:\r" => vec![entry("docs", true), entry("src", true), entry("a.txt", false)],
            r"C:\r\src" => vec![Entry { path: PathBuf::from(r"C:\r\src\main.rs"), name: "main.rs".into(), dir: false }],
            other => panic!("leu {other}, que está fechada"),
        };
        let mut lines = Vec::new();
        let roots = [PathBuf::from(r"C:\r"), PathBuf::from(r"C:\r\src"), PathBuf::from(r"D:\")];
        build(&roots, &open, &shut, &mut list, &mut lines);
        let shown: Vec<(&str, usize, bool, Option<usize>)> =
            lines.iter().map(|l| (l.entry.name.as_str(), l.depth, l.open, l.root)).collect();
        assert_eq!(
            shown,
            [
                ("r", 0, true, Some(0)),
                ("docs", 1, false, None),
                ("src", 1, true, None),
                ("main.rs", 2, false, None),
                ("a.txt", 1, false, None),
                ("src", 0, false, Some(1)),
                (r"D:\", 0, false, Some(2)),
            ]
        );
    }
}
