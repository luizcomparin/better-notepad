//! Navegador de pastas da barra lateral, abaixo dos favoritos, como o Explorer do VS Code: uma
//! pasta escolhida pelo usuário, mostrada em árvore. Só as pastas abertas são lidas, uma vez, e a
//! leitura é guardada até a janela voltar a ser ativada ou o usuário pedir para atualizar.

use super::{sidebar, tabs, wide, Ui};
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
    /// 0 para os itens da pasta raiz.
    pub depth: usize,
    /// Pasta aberta (só vale para pastas).
    pub open: bool,
}

thread_local! {
    static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// Seção recolhida.
    static COLLAPSED: Cell<bool> = const { Cell::new(false) };
    /// Pastas abertas na árvore.
    static OPEN: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    /// Conteúdo já lido de cada pasta.
    static CACHE: RefCell<HashMap<PathBuf, Vec<Entry>>> = RefCell::new(HashMap::new());
}

// ---------- Estado lembrado ----------

/// Configurações guardadas no banco: pasta raiz, seção recolhida e pastas abertas (uma por linha).
pub fn settings() -> (String, bool, String) {
    let root = ROOT.with_borrow(|root| root.as_ref().map_or_else(String::new, |p| p.display().to_string()));
    let open = OPEN.with_borrow(|open| {
        let mut list: Vec<String> = open.iter().map(|p| p.display().to_string()).collect();
        list.sort();
        list.join("\n")
    });
    (root, COLLAPSED.get(), open)
}

pub fn load_settings(root: Option<String>, collapsed: Option<bool>, open: Option<String>) {
    ROOT.set(root.filter(|r| !r.is_empty()).map(PathBuf::from));
    COLLAPSED.set(collapsed.unwrap_or(false));
    OPEN.set(open.unwrap_or_default().lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect());
}

pub fn root() -> Option<PathBuf> {
    ROOT.with_borrow(Clone::clone)
}

pub fn is_collapsed() -> bool {
    COLLAPSED.get()
}

pub fn toggle_collapsed() {
    COLLAPSED.set(!COLLAPSED.get());
}

/// Troca a pasta mostrada (`None` fecha a pasta).
pub fn set_root(root: Option<PathBuf>) {
    ROOT.set(root);
    OPEN.with_borrow_mut(HashSet::clear);
    COLLAPSED.set(false);
    forget();
}

// ---------- Árvore ----------

/// Esquece o que foi lido: a árvore é relida quando for desenhada de novo.
pub fn forget() {
    CACHE.with_borrow_mut(HashMap::clear);
}

/// Esquece o que foi lido, a não ser numa pasta de rede, onde reler poderia congelar a janela.
pub fn forget_local() {
    if !root().is_some_and(|r| r.to_string_lossy().starts_with("\\\\")) {
        forget();
    }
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

/// As linhas da árvore, da pasta raiz para baixo, entrando só nas pastas abertas.
pub fn lines() -> Vec<Line> {
    let Some(root) = root().filter(|_| !COLLAPSED.get()) else {
        return Vec::new();
    };
    let open = OPEN.with_borrow(Clone::clone);
    let mut lines = Vec::new();
    walk(&root, 0, &open, &mut |dir| children(dir), &mut lines);
    lines
}

fn walk(dir: &Path, depth: usize, open: &HashSet<PathBuf>, list: &mut dyn FnMut(&Path) -> Vec<Entry>, lines: &mut Vec<Line>) {
    for entry in list(dir) {
        let expanded = entry.dir && open.contains(&entry.path);
        let path = entry.path.clone();
        lines.push(Line { entry, depth, open: expanded });
        if expanded {
            walk(&path, depth + 1, open, list, lines);
        }
    }
}

/// Abre ou fecha uma pasta da árvore. Ao abrir, ela é relida.
pub fn toggle(dir: &Path) {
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

// ---------- Escolher a pasta ----------

const CLSID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const FOS_PICKFOLDERS: u32 = 0x20;
const FOS_FORCEFILESYSTEM: u32 = 0x40;
const SIGDN_FILESYSPATH: i32 = 0x8005_8000_u32 as i32;

/// Método `index` da tabela de um objeto COM. `windows-sys` não traz as interfaces, só as funções.
unsafe fn method<F: Copy>(object: *mut c_void, index: usize) -> F {
    let table = *(object as *const *const usize);
    std::mem::transmute_copy(&*table.add(index))
}

unsafe fn release(object: *mut c_void) {
    method::<unsafe extern "system" fn(*mut c_void) -> u32>(object, 2)(object);
}

/// Diálogo de escolher pasta do Windows (IFileOpenDialog). Começa em `start`, se houver.
unsafe fn pick_folder(ui: Ui, start: Option<&Path>) -> Option<PathBuf> {
    let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
    let mut dialog: *mut c_void = null_mut();
    let mut chosen = None;
    if CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, null_mut(), CLSCTX_INPROC_SERVER, &IID_FILE_OPEN_DIALOG, &mut dialog) >= 0 {
        // Índices na tabela do IFileOpenDialog: 3 Show, 9 SetOptions, 10 GetOptions, 12 SetFolder, 20 GetResult.
        let mut options = 0u32;
        method::<unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT>(dialog, 10)(dialog, &mut options);
        method::<unsafe extern "system" fn(*mut c_void, u32) -> HRESULT>(dialog, 9)(dialog, options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        if let Some(start) = start.filter(|s| s.is_dir()) {
            let mut item: *mut c_void = null_mut();
            if SHCreateItemFromParsingName(wide(&start.display().to_string()).as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item) >= 0 {
                method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT>(dialog, 12)(dialog, item);
                release(item);
            }
        }
        if method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT>(dialog, 3)(dialog, ui.main) >= 0 {
            let mut item: *mut c_void = null_mut();
            if method::<unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT>(dialog, 20)(dialog, &mut item) >= 0 {
                // IShellItem: 5 GetDisplayName.
                let mut name: PWSTR = null_mut();
                if method::<unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT>(item, 5)(item, SIGDN_FILESYSPATH, &mut name) >= 0 {
                    let len = (0..).take_while(|&i| *name.add(i) != 0).count();
                    chosen = Some(PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(name, len))));
                    CoTaskMemFree(name as *const c_void);
                }
                release(item);
            }
        }
        release(dialog);
    }
    if initialized {
        CoUninitialize();
    }
    chosen
}

/// Pede a pasta a mostrar e mostra a barra lateral, se estiver escondida. O diálogo começa na
/// pasta atual ou na do arquivo da aba ativa.
pub unsafe fn choose(ui: Ui) {
    let start = root().or_else(|| tabs::with(|tab| tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf)));
    if let Some(folder) = pick_folder(ui, start.as_deref()) {
        set_root(Some(folder));
        if !sidebar::is_shown() {
            sidebar::toggle(ui);
        }
        sidebar::refresh();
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
    fn only_open_folders_are_walked() {
        let open: HashSet<PathBuf> = [PathBuf::from(r"C:\r\src")].into();
        let mut list = |dir: &Path| match dir.to_str().unwrap() {
            r"C:\r" => vec![entry("docs", true), entry("src", true), entry("a.txt", false)],
            r"C:\r\src" => vec![Entry { path: PathBuf::from(r"C:\r\src\main.rs"), name: "main.rs".into(), dir: false }],
            other => panic!("leu {other}, que está fechada"),
        };
        let mut lines = Vec::new();
        walk(Path::new(r"C:\r"), 0, &open, &mut list, &mut lines);
        let shown: Vec<(&str, usize, bool)> = lines.iter().map(|l| (l.entry.name.as_str(), l.depth, l.open)).collect();
        assert_eq!(shown, [("docs", 0, false), ("src", 0, true), ("main.rs", 1, false), ("a.txt", 0, false)]);
    }
}
