//! Abas: cada uma tem seu editor, criado só quando ela é aberta pela primeira vez.
//! Abas podem ser reunidas em grupos com nome e cor, que se recolhem numa pílula.

use super::drop;
use super::editor::{self, Range};
use super::highlight;
use super::pathbar;
use super::preview;
use super::prompt;
use super::session::{self, Delivery};
use super::sidebar;
use super::theme;
use super::viewer;
use super::{confirm_discard, layout, message, scale, send, update_title, wide, Ui, WRAPPED};
use crate::document::{self, Format, Stamp};
use crate::markdown;
use crate::scintilla::{SCI_DOCLINEFROMVISIBLE, SCI_GETFIRSTVISIBLELINE, SCI_GETLINECOUNT};
use crate::store::{Arrangement, Place, SavedGroup, SavedTab};
use std::cell::{Cell, RefCell};
use std::io;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, ReleaseCapture, SetCapture, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Tab {
    id: i64,
    /// Nulo enquanto a aba restaurada não for aberta; os dados esperam em `pending`.
    edit: HWND,
    pending: Option<SavedTab>,
    pub path: Option<PathBuf>,
    pub format: Format,
    /// Estado do arquivo quando foi lido ou gravado por nós.
    pub stamp: Option<Stamp>,
    /// Há mudanças que ainda não estão no banco.
    dirty: bool,
    /// Primeira linha do texto: é o nome das abas sem arquivo.
    title: String,
    pub disk: Disk,
    /// Quanto texto as recargas já deixaram no histórico de desfazer, em bytes.
    reloaded: usize,
    /// Mostra o Markdown formatado em vez do código.
    pub preview: bool,
    /// Aba sem arquivo criada como Markdown ("Novo arquivo .md"). Com arquivo, vale a extensão.
    markdown: bool,
    /// Grupo a que pertence. As abas de um grupo ficam sempre juntas na lista (`rearrange`).
    group: Option<i64>,
}

/// Grupo de abas. A ordem dos grupos é a das abas deles.
struct Group {
    id: i64,
    name: String,
    /// Índice em `theme::GROUP_COLORS`.
    color: usize,
    /// Mostrado como uma pílula, sem as abas.
    collapsed: bool,
    /// Está nos favoritos da barra lateral.
    favorite: bool,
    /// Aberto na barra lateral, mostrando as abas.
    listed: bool,
    /// Ordem das abas na barra lateral (ids). As que não estão aqui vêm no fim, na ordem da barra de abas.
    order: Vec<i64>,
    /// Posição entre os grupos favoritos da barra lateral (menor vem antes).
    rank: i64,
}

/// Situação do arquivo no disco em relação ao que a aba leu ou gravou.
#[derive(Clone, Copy, PartialEq)]
pub enum Disk {
    Same,
    Changed,
    /// Sumiu há uma verificação; pode ser só outro programa regravando.
    Vanished,
    Deleted,
}

/// Aba fechada que ainda pode ser reaberta.
struct Closed {
    index: usize,
    tab: SavedTab,
}

const MAX_CLOSED: usize = 10;
// De winbase.h e winuser.h.
const DRIVE_REMOTE: u32 = 4;
const MK_LBUTTON: usize = 1;

thread_local! {
    static TABS: RefCell<Vec<Tab>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: Cell<usize> = const { Cell::new(0) };
    static EDIT: Cell<HWND> = const { Cell::new(null_mut()) };
    static CREATED: Cell<i64> = const { Cell::new(0) };
    static CLOSED: RefCell<Vec<Closed>> = const { RefCell::new(Vec::new()) };
    /// Rolagem da barra de abas, em pixels: a do quadro atual e a de destino.
    static SCROLL: Cell<f32> = const { Cell::new(0.0) };
    static TARGET: Cell<f32> = const { Cell::new(0.0) };
    /// Preenchido enquanto a animação roda.
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    static DRAG: Cell<Drag> = const { Cell::new(Drag::Nothing) };
    static DRAG_X: Cell<i32> = const { Cell::new(0) };
    /// Onde o botão foi apertado, e se o mouse já se afastou de lá: aí não é mais um clique.
    static DRAG_START: Cell<i32> = const { Cell::new(0) };
    static MOVED: Cell<bool> = const { Cell::new(false) };
    static GROUPS: RefCell<Vec<Group>> = const { RefCell::new(Vec::new()) };
    /// Grupo recolhido sob a aba arrastada: soltá-la ali a põe no grupo.
    static HOVER: Cell<Option<i64>> = const { Cell::new(None) };
    /// Dica flutuante com o caminho da aba ou o nome do grupo sob o mouse.
    static TIP: Cell<HWND> = const { Cell::new(null_mut()) };
    /// O que a dica mostra agora: texto e retângulo (`None`: nada).
    static TIP_ON: RefCell<Option<(String, [i32; 4])>> = const { RefCell::new(None) };
    /// Dica que acompanha o mouse quando a aba arrastada está sobre outra janela, e essa janela.
    static DROP_TIP: Cell<HWND> = const { Cell::new(null_mut()) };
    static DROP_TARGET: Cell<HWND> = const { Cell::new(null_mut()) };
}

impl Tab {
    fn new() -> Tab {
        Tab {
            id: new_id(),
            edit: null_mut(),
            pending: None,
            path: None,
            format: Format::default(),
            stamp: None,
            dirty: true,
            title: String::new(),
            disk: Disk::Same,
            reloaded: 0,
            preview: false,
            markdown: false,
            group: None,
        }
    }

    /// Aba que só será carregada quando for ativada.
    fn from_saved(saved: SavedTab) -> Tab {
        Tab {
            id: saved.id,
            path: saved.path.as_ref().map(PathBuf::from),
            format: saved.format,
            stamp: saved.stamp,
            dirty: false,
            title: saved.content.as_deref().map_or_else(String::new, title_of),
            preview: saved.preview,
            markdown: saved.markdown,
            group: saved.group,
            pending: Some(saved),
            ..Tab::new()
        }
    }

    pub fn is_markdown(&self) -> bool {
        match self.path.as_deref() {
            Some(path) => markdown::is_markdown(path),
            None => self.markdown,
        }
    }

    /// Extensão sugerida ao salvar pela primeira vez.
    pub fn extension(&self) -> &'static str {
        if self.is_markdown() { "md" } else { "txt" }
    }

    pub fn name(&self) -> String {
        match self.path.as_deref().and_then(Path::file_name) {
            Some(name) => name.to_string_lossy().into_owned(),
            None if self.title.is_empty() && self.markdown => "Sem título.md".to_owned(),
            None if self.title.is_empty() => "Sem título".to_owned(),
            None => self.title.clone(),
        }
    }

    /// Sugestão de nome ao salvar pela primeira vez.
    pub fn suggested_file_name(&self) -> Option<String> {
        let name: String = self.title.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect();
        let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
        (!name.is_empty()).then(|| format!("{name}.{}", self.extension()))
    }
}

fn new_id() -> i64 {
    CREATED.set(CREATED.get() + 1);
    session::first_tab_id() + CREATED.get()
}

/// Primeira linha com algum texto, encurtada. Sem o `#` de título do Markdown.
fn title_of(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    let line = match line[hashes..].strip_prefix(' ') {
        Some(rest) if (1..=6).contains(&hashes) => rest.trim_start(),
        _ => line,
    };
    let clean: String = line.chars().map(|c| if c.is_control() { ' ' } else { c }).take(40).collect();
    clean.trim().to_owned()
}

/// Acessa a aba ativa. Não chame a API do Windows dentro de `f`.
pub fn with<R>(f: impl FnOnce(&mut Tab) -> R) -> R {
    TABS.with_borrow_mut(|tabs| f(&mut tabs[ACTIVE.get()]))
}

pub fn format() -> Format {
    with(|tab| tab.format)
}

pub fn active_edit() -> HWND {
    EDIT.get()
}

/// Editores que já existem.
pub fn edits() -> Vec<HWND> {
    TABS.with_borrow(|tabs| tabs.iter().map(|t| t.edit).filter(|e| !e.is_null()).collect())
}

fn index_of(id: i64) -> Option<usize> {
    TABS.with_borrow(|tabs| tabs.iter().position(|t| t.id == id))
}

/// Grupo de cada aba, na ordem da barra.
fn slots() -> Vec<Option<i64>> {
    TABS.with_borrow(|tabs| tabs.iter().map(|t| t.group).collect())
}

fn is_collapsed(group: Option<i64>) -> bool {
    group.is_some_and(|id| GROUPS.with_borrow(|groups| groups.iter().any(|g| g.id == id && g.collapsed)))
}

/// A aba está dentro de um grupo recolhido.
fn hidden(index: usize) -> bool {
    is_collapsed(TABS.with_borrow(|tabs| tabs.get(index).and_then(|t| t.group)))
}

/// Primeira e última aba do grupo.
fn span(slots: &[Option<i64>], group: i64) -> Option<(usize, usize)> {
    Some((slots.iter().position(|&g| g == Some(group))?, slots.iter().rposition(|&g| g == Some(group))?))
}

/// Ordem que junta as abas de cada grupo logo depois da primeira delas.
fn gather(slots: &[Option<i64>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(slots.len());
    let mut placed = vec![false; slots.len()];
    for (index, &group) in slots.iter().enumerate() {
        if placed[index] {
            continue;
        }
        let members: Vec<usize> = match group {
            None => vec![index],
            Some(_) => (index..slots.len()).filter(|&other| slots[other] == group).collect(),
        };
        for member in members {
            placed[member] = true;
            order.push(member);
        }
    }
    order
}

/// Muda a lista de abas mantendo a ativa, as abas de cada grupo juntas e só os grupos que têm abas.
fn rearrange<R>(change: impl FnOnce(&mut Vec<Tab>) -> R) -> R {
    TABS.with_borrow_mut(|tabs| {
        let active = tabs.get(ACTIVE.get()).map(|t| t.id);
        let result = change(tabs);
        let order = gather(&tabs.iter().map(|t| t.group).collect::<Vec<_>>());
        let mut taken: Vec<Option<Tab>> = tabs.drain(..).map(Some).collect();
        tabs.extend(order.into_iter().filter_map(|index| taken[index].take()));
        if let Some(index) = active.and_then(|id| tabs.iter().position(|t| t.id == id)) {
            ACTIVE.set(index);
        }
        GROUPS.with_borrow_mut(|groups| groups.retain(|g| tabs.iter().any(|t| t.group == Some(g.id))));
        result
    })
}

struct Label {
    name: String,
    /// Tem alterações não salvas.
    modified: bool,
    /// Só nas abas de Markdown: se estão mostrando o texto formatado.
    preview: Option<bool>,
    /// O arquivo está nos favoritos: aparece uma estrela.
    favorite: bool,
}

unsafe fn labels() -> Vec<Label> {
    let tabs: Vec<_> = TABS.with_borrow(|tabs| {
        let drafted = |t: &Tab| t.pending.as_ref().is_some_and(|p| p.content.is_some());
        let favorite = |t: &Tab| t.path.as_deref().is_some_and(sidebar::is_favorite);
        tabs.iter().map(|t| (t.name(), t.edit, drafted(t), t.is_markdown().then_some(t.preview), favorite(t))).collect()
    });
    let modified = |edit: HWND| !edit.is_null() && unsafe { editor::is_modified(edit) };
    let label =
        |(name, edit, drafted, preview, favorite)| Label { name, modified: drafted || modified(edit), preview, favorite };
    tabs.into_iter().map(label).collect()
}

/// O texto de um editor mudou. Chamada no meio da alteração, então só anota.
pub fn mark_dirty(edit: HWND) {
    TABS.with_borrow_mut(|tabs| tabs.iter_mut().filter(|t| t.edit == edit).for_each(|t| t.dirty = true));
}

/// O conteúdo da aba ativa mudou: grava no banco daqui a pouco.
pub unsafe fn touch(ui: Ui) {
    let title = title_of(&editor::beginning(EDIT.get()));
    with(|tab| {
        tab.dirty = true;
        tab.title = title;
    });
    sync_markdown(ui);
    if preview::is_shown() {
        // Texto trocado sem digitação: recarga do disco ou desfazer pelo menu.
        preview::render(ui);
    }
    update_title(ui);
    session::schedule(ui, editor::length(EDIT.get()));
}

// ---------- Markdown ----------

/// Cores do editor conforme a extensão. Uma aba que deixou de ser Markdown volta para o código.
unsafe fn sync_markdown(ui: Ui) {
    let markdown = with(|tab| tab.is_markdown());
    if highlight::set_markdown(EDIT.get(), markdown) {
        // A barra de formatação apareceu ou sumiu.
        layout(ui);
    }
    if !markdown && with(|tab| std::mem::take(&mut tab.preview)) {
        show_view(ui);
    }
}

/// Onde o editor está, de 0 a 1, para a visão formatada abrir mais ou menos no mesmo trecho.
unsafe fn scroll_fraction(edit: HWND) -> f32 {
    let line = send(edit, SCI_DOCLINEFROMVISIBLE, send(edit, SCI_GETFIRSTVISIBLELINE, 0, 0) as usize, 0);
    line as f32 / send(edit, SCI_GETLINECOUNT, 0, 0).max(1) as f32
}

/// Mostra o editor ou a visão formatada da aba ativa, e põe o foco nele.
unsafe fn show_view(ui: Ui) {
    let edit = EDIT.get();
    if with(|tab| tab.preview) {
        preview::show(ui, scroll_fraction(edit));
        ShowWindow(edit, SW_HIDE);
        SetFocus(preview::window());
    } else {
        preview::hide();
        layout(ui);
        ShowWindow(edit, SW_SHOW);
        SetFocus(edit);
    }
}

/// Alterna entre código e texto formatado. Só vale para arquivos Markdown.
pub unsafe fn toggle_preview(ui: Ui) {
    if !with(|tab| tab.is_markdown()) {
        return;
    }
    with(|tab| tab.preview = !tab.preview);
    show_view(ui);
    update_title(ui);
    session::schedule(ui, 0);
}

/// A aba ativa é de Markdown. Vale também antes de haver abas, durante a abertura.
pub fn active_is_markdown() -> bool {
    TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).is_some_and(Tab::is_markdown))
}

pub fn previewing() -> bool {
    TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).is_some_and(|tab| tab.preview))
}

// ---------- Abrir, trocar e fechar ----------

unsafe fn create_editor(ui: Ui) -> HWND {
    let edit = editor::create(ui.main, WS_CHILD);
    drop::install(ui.main, edit, true);
    theme::style_editor(edit);
    editor::set_wrap(edit, WRAPPED.get());
    edit
}

pub unsafe fn activate(ui: Ui, index: usize) {
    viewer::close();
    let (id, mut edit, pending, group) = TABS.with_borrow_mut(|tabs| {
        let tab = &mut tabs[index];
        (tab.id, tab.edit, tab.pending.take(), tab.group)
    });
    // Ir para uma aba de um grupo recolhido abre o grupo.
    let expand = is_collapsed(group);
    if expand {
        set_collapsed_flag(group, false);
    }
    if edit.is_null() {
        edit = create_editor(ui);
        TABS.with_borrow_mut(|tabs| tabs[index].edit = edit);
    }
    ACTIVE.set(index);
    EDIT.set(edit);
    if let Some(saved) = pending {
        if let Err(e) = restore(saved) {
            let name = with(|tab| tab.path.as_ref().map_or_else(String::new, |p| p.display().to_string()));
            message(ui.main, &format!("Não foi possível reabrir {name}.\n\n{e}"), MB_ICONWARNING);
            if let Some(index) = index_of(id) {
                remove(ui, index);
            }
            return;
        }
    }
    if expand {
        layout(ui);
        session::schedule(ui, 0);
    }
    reveal_active(ui);
    for other in edits() {
        if other != edit {
            ShowWindow(other, SW_HIDE);
        }
    }
    highlight::set_markdown(edit, with(|tab| tab.is_markdown()));
    with(|tab| tab.preview &= tab.is_markdown());
    show_view(ui);
    update_title(ui);
    check_disk(ui, false);
}

/// Preenche a aba ativa com o que estava guardado no banco.
unsafe fn restore(saved: SavedTab) -> io::Result<()> {
    let path = with(|tab| tab.path.clone());
    match (saved.content, path) {
        (Some(content), _) => {
            editor::set_text(EDIT.get(), &content);
            editor::force_modified(EDIT.get());
        }
        (None, Some(path)) => match read(&path) {
            // Caminho novo, que ainda não tinha sido salvo.
            Err(e) if e.kind() == io::ErrorKind::NotFound && saved.stamp.is_none() => {}
            result => result?,
        },
        (None, None) => {}
    }
    editor::select(EDIT.get(), Range::caret((saved.caret as isize).min(editor::length(EDIT.get()) as isize)));
    Ok(())
}

/// Lê o arquivo para dentro da aba ativa.
unsafe fn read(path: &Path) -> io::Result<()> {
    let stamp = document::stamp(path);
    let (text, format) = document::read_file(path)?;
    with(|tab| {
        tab.path = Some(path.to_owned());
        tab.format = format;
        tab.stamp = stamp;
        tab.disk = Disk::Same;
    });
    editor::set_text(EDIT.get(), &text);
    Ok(())
}

pub unsafe fn open_blank(ui: Ui) {
    open_new(ui, Tab::new());
}

/// Aba sem arquivo que já é Markdown: cores, barra de formatação e visão formatada.
pub unsafe fn open_blank_markdown(ui: Ui) {
    open_new(ui, Tab { markdown: true, ..Tab::new() });
}

unsafe fn open_new(ui: Ui, tab: Tab) {
    let index = TABS.with_borrow_mut(|tabs| {
        tabs.push(tab);
        tabs.len() - 1
    });
    activate(ui, index);
    session::schedule(ui, 0);
}

/// Aba vazia e sem arquivo, que pode ser reaproveitada.
unsafe fn active_is_pristine() -> bool {
    let edit = EDIT.get();
    !edit.is_null() && with(|tab| tab.path.is_none()) && !editor::is_modified(edit) && editor::length(edit) == 0
}

fn find_path(path: &Path) -> Option<usize> {
    let key = |path: &Path| path.to_string_lossy().to_lowercase();
    let wanted = key(path);
    TABS.with_borrow(|tabs| tabs.iter().position(|t| t.path.as_deref().map(key).as_ref() == Some(&wanted)))
}

/// Abre o arquivo numa aba, ou vai para a que já o mostra. Um caminho que não existe só é criado ao salvar.
pub unsafe fn open_path(ui: Ui, path: &Path) {
    if let Some(index) = find_path(path) {
        activate(ui, index);
        return;
    }
    let previous = TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map(|t| t.id));
    let reused = active_is_pristine();
    if !reused {
        open_blank(ui);
    }
    match read(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            message(ui.main, &format!("Não foi possível abrir {}.\n\n{e}", path.display()), MB_ICONERROR);
            if !reused {
                remove(ui, ACTIVE.get());
                if let Some(index) = previous.and_then(index_of) {
                    activate(ui, index);
                }
            }
            return;
        }
        Err(_) => with(|tab| tab.path = Some(path.to_owned())),
        Ok(()) => session::add_recent(path),
    }
    touch(ui);
}

// ---------- Mudanças no disco ----------

/// Acima disso, recarregar sozinho travaria a digitação.
const MAX_AUTO_RELOAD: i64 = 2_000_000;
/// 64 MB de histórico vindo só de recargas.
const MAX_RELOAD_HISTORY: usize = 64 * 1024 * 1024;

/// Só discos locais: consultar uma rede fora do ar congelaria a janela.
fn is_local(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    unsafe { GetDriveTypeW(wide(&format!("{}:\\", letter as char)).as_ptr()) != DRIVE_REMOTE }
}

/// Nota se outro programa mexeu no arquivo da aba ativa. Sem alterações locais, recarrega;
/// com alterações, só avisa na barra de status. `periodic`: chamada pelo timer.
pub unsafe fn check_disk(ui: Ui, periodic: bool) {
    if IsWindowEnabled(ui.main) == 0 || IsIconic(ui.main) != 0 || EDIT.get().is_null() {
        return;
    }
    let (path, stamp, before) = with(|tab| (tab.path.clone(), tab.stamp, tab.disk));
    let (Some(path), Some(stamp)) = (path, stamp) else {
        return;
    };
    if !is_local(&path) {
        return;
    }
    let after = match document::stamp(&path) {
        Some(on_disk) if on_disk == stamp => Disk::Same,
        Some(on_disk) => {
            let unmodified = !editor::is_modified(EDIT.get());
            // Se a leitura falhar (arquivo em uso), tenta de novo na próxima vez.
            if unmodified && on_disk.size <= MAX_AUTO_RELOAD && reload(ui).is_ok() {
                return;
            }
            Disk::Changed
        }
        None if before == Disk::Deleted || (before == Disk::Vanished && periodic) => Disk::Deleted,
        None => Disk::Vanished,
    };
    if after == before {
        return;
    }
    with(|tab| tab.disk = after);
    if after == Disk::Deleted {
        // Esta aba passa a ser a única cópia: vira rascunho, guardado no banco.
        editor::force_modified(EDIT.get());
        touch(ui);
    }
    update_title(ui);
}

/// Troca o texto da aba ativa pelo que está no disco. Dá para desfazer.
pub unsafe fn reload(ui: Ui) -> io::Result<()> {
    let Some(path) = with(|tab| tab.path.clone()) else {
        return Ok(());
    };
    let stamp = document::stamp(&path);
    let (text, format) = document::read_file(&path)?;
    with(|tab| {
        tab.format = format;
        tab.stamp = stamp;
        tab.disk = Disk::Same;
    });
    let size = editor::reload_text(EDIT.get(), &text);
    let total = with(|tab| {
        tab.reloaded += size;
        tab.reloaded
    });
    if total > MAX_RELOAD_HISTORY {
        // Um arquivo grande regravado sem parar por outro programa encheria a memória.
        editor::forget_history(EDIT.get());
        with(|tab| tab.reloaded = 0);
    }
    touch(ui);
    Ok(())
}

// ---------- Fechar e reabrir ----------

/// Tira a aba sem perguntar nada. Sempre sobra pelo menos uma.
unsafe fn remove(ui: Ui, index: usize) {
    // Fechar a última aba de um grupo favorito fecha o grupo: ele fica guardado para voltar.
    let ending = TABS.with_borrow(|tabs| {
        let group = tabs[index].group?;
        let alone = tabs.iter().filter(|t| t.group == Some(group)).count() == 1;
        let path = tabs[index].path.as_ref()?.to_str()?.to_owned();
        alone.then_some((group, path))
    });
    if let Some((group, path)) = ending {
        remember_group(group, vec![path]);
    }
    let (tab, left) = TABS.with_borrow_mut(|tabs| (tabs.remove(index), tabs.len()));
    let active = ACTIVE.get();
    if left == 0 {
        open_blank(ui);
    } else if index == active {
        activate(ui, index.min(left - 1));
    } else if index < active {
        ACTIVE.set(active - 1);
    }
    if !tab.edit.is_null() {
        editor::forget(tab.edit);
        DestroyWindow(tab.edit);
    }
    // Um grupo que ficou sem abas deixa de existir.
    rearrange(|_| ());
    layout(ui);
    session::persist(ui);
}

/// Fecha a aba, oferecendo salvar. Fechar a última fecha a janela.
pub unsafe fn close(ui: Ui, index: usize) {
    let last = TABS.with_borrow(Vec::len) == 1;
    if close_tab(ui, index) && last {
        send(ui.main, WM_CLOSE, 0, 0);
    }
}

/// Fecha a aba, oferecendo salvar. `false` se o usuário cancelar. Sem abas, abre uma vazia.
unsafe fn close_tab(ui: Ui, index: usize) -> bool {
    if labels()[index].modified {
        activate(ui, index);
        if !confirm_discard(ui) {
            return false;
        }
    }
    remember_closed(index);
    remove(ui, index);
    true
}

/// Guarda a aba para Ctrl+Shift+T, com o texto que o usuário escolheu não salvar.
unsafe fn remember_closed(index: usize) {
    let (edit, saved) = TABS.with_borrow(|tabs| (tabs[index].edit, saved_tab(&tabs[index])));
    let pending = TABS.with_borrow(|tabs| tabs[index].pending.clone());
    let mut tab = pending.unwrap_or(saved);
    tab.group = TABS.with_borrow(|tabs| tabs[index].group);
    if !edit.is_null() {
        tab.caret = editor::selection(edit).start as i32;
        if editor::is_modified(edit) && editor::length(edit) > 0 {
            tab.content = Some(editor::get_text(edit));
        }
    }
    if tab.path.is_some() || tab.content.is_some() {
        CLOSED.with_borrow_mut(|closed| {
            closed.push(Closed { index, tab });
            if closed.len() > MAX_CLOSED {
                closed.remove(0);
            }
        });
    }
}

pub fn can_reopen() -> bool {
    CLOSED.with_borrow(|closed| !closed.is_empty())
}

pub unsafe fn reopen_closed(ui: Ui) {
    let Some(Closed { index, mut tab }) = CLOSED.with_borrow_mut(Vec::pop) else {
        return;
    };
    if let (Some(path), None) = (&tab.path, &tab.content) {
        // Sem rascunho, é só abrir o arquivo; ele pode já estar em outra aba.
        if let Some(open) = find_path(Path::new(path)) {
            activate(ui, open);
            return;
        }
    }
    tab.id = new_id();
    // Volta para o grupo, se ele ainda existir.
    if tab.group.is_some_and(|id| GROUPS.with_borrow(|groups| groups.iter().all(|g| g.id != id))) {
        tab.group = None;
    }
    let id = tab.id;
    let mut restored = Tab::from_saved(tab);
    restored.dirty = true;
    rearrange(|tabs| tabs.insert(index.min(tabs.len()), restored));
    activate(ui, index_of(id).unwrap_or(0));
    session::schedule(ui, 0);
}

pub unsafe fn close_active(ui: Ui) {
    close(ui, ACTIVE.get());
}

/// Próxima aba ou anterior, pulando as de grupos recolhidos.
pub unsafe fn cycle(ui: Ui, forward: bool) {
    let (count, active) = (TABS.with_borrow(Vec::len), ACTIVE.get());
    let step = |k: usize| if forward { (active + k) % count } else { (active + count - k) % count };
    let next = (1..count).map(step).find(|&index| !hidden(index)).unwrap_or(step(1));
    activate(ui, next);
}

/// Pergunta sobre cada aba não salva. `false` se o usuário cancelar.
pub unsafe fn confirm_all(ui: Ui) -> bool {
    for (index, label) in labels().into_iter().enumerate() {
        if label.modified {
            activate(ui, index);
            if !confirm_discard(ui) {
                return false;
            }
        }
    }
    true
}

// ---------- Sessão ----------

/// Carrega abas e grupos do banco, sem abrir nenhuma aba. Devolve a que estava ativa.
pub fn load_saved((saved, groups): (Vec<SavedTab>, Vec<SavedGroup>)) -> Option<usize> {
    // Abas vazias não valem a pena trazer de volta.
    let saved: Vec<_> = saved.into_iter().filter(|s| s.path.is_some() || s.content.is_some()).collect();
    let active = saved.iter().rposition(|s| s.active).or(saved.len().checked_sub(1)).map(|i| saved[i].id);
    let ids: Vec<i64> = groups.iter().map(|g| g.id).collect();
    let group = |g: SavedGroup| Group {
        id: g.id,
        name: g.name,
        color: g.color,
        collapsed: g.collapsed,
        favorite: g.favorite,
        listed: g.listed,
        order: g.order,
        rank: g.rank,
    };
    GROUPS.set(groups.into_iter().map(group).collect());
    TABS.set(saved.into_iter().map(Tab::from_saved).collect());
    rearrange(|tabs| {
        // Aba de um grupo que não existe mais fica solta.
        for tab in tabs.iter_mut().filter(|t| t.group.is_some_and(|g| !ids.contains(&g))) {
            tab.group = None;
        }
    });
    active.and_then(index_of)
}

/// Dados da aba sem o texto, que só o editor tem.
fn saved_tab(tab: &Tab) -> SavedTab {
    SavedTab {
        id: tab.id,
        path: tab.path.as_ref().and_then(|p| p.to_str()).map(Into::into),
        format: tab.format,
        stamp: tab.stamp,
        content: None,
        caret: tab.pending.as_ref().map_or(0, |p| p.caret),
        active: false,
        preview: tab.preview,
        markdown: tab.markdown,
        group: tab.group,
    }
}

/// O que precisa ir para o banco: abas alteradas e a ordem de todas.
pub unsafe fn snapshot() -> (Vec<SavedTab>, Arrangement) {
    let tabs: Vec<(HWND, bool, SavedTab)> =
        TABS.with_borrow(|tabs| tabs.iter().map(|t| (t.edit, t.dirty, saved_tab(t))).collect());
    let active = TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map_or(0, |t| t.id));
    let groups = GROUPS.with_borrow(|groups| {
        let saved = |g: &Group| SavedGroup {
            id: g.id,
            name: g.name.clone(),
            color: g.color,
            collapsed: g.collapsed,
            favorite: g.favorite,
            listed: g.listed,
            order: g.order.clone(),
            rank: g.rank,
        };
        groups.iter().map(saved).collect()
    });
    let mut arrangement = Arrangement { tabs: Vec::new(), groups, active };
    let mut changed = Vec::new();
    for (edit, dirty, mut tab) in tabs {
        if !edit.is_null() {
            tab.caret = editor::selection(edit).start as i32;
        }
        arrangement.tabs.push(Place { id: tab.id, caret: tab.caret, preview: tab.preview, group: tab.group });
        if dirty && !edit.is_null() {
            if editor::is_modified(edit) {
                tab.content = Some(editor::get_text(edit));
            }
            changed.push(tab);
        }
    }
    (changed, arrangement)
}

pub fn mark_persisted() {
    TABS.with_borrow_mut(|tabs| tabs.iter_mut().for_each(|tab| tab.dirty = false));
}

// ---------- Outras janelas ----------

pub fn is_open(path: &Path) -> bool {
    find_path(path).is_some()
}

/// A aba como vai para outra janela: com o texto, se tem alterações não salvas.
unsafe fn transfer(index: usize) -> SavedTab {
    let (edit, saved, pending) = TABS.with_borrow(|tabs| (tabs[index].edit, saved_tab(&tabs[index]), tabs[index].pending.clone()));
    let mut tab = pending.unwrap_or(saved);
    if !edit.is_null() {
        tab.caret = editor::selection(edit).start as i32;
        tab.content = editor::is_modified(edit).then(|| editor::get_text(edit));
    }
    tab
}

/// Manda a aba para outra janela do app (`None`: uma janela nova) e a tira desta, sem perguntar
/// nada: o texto não salvo vai junto. Era a única aba: esta janela fecha.
unsafe fn send_away(ui: Ui, id: i64, window: Option<HWND>) {
    let Some(index) = index_of(id) else {
        return;
    };
    let tab = transfer(index);
    let window = match window {
        Some(window) => window,
        None => match session::new_window() {
            Ok(window) => window,
            Err(e) => {
                message(ui.main, &format!("Não foi possível abrir outra janela.\n\n{e}"), MB_ICONERROR);
                return;
            }
        },
    };
    let problem = match session::send_tab(window, &tab) {
        Delivery::Done => None,
        Delivery::Busy => Some("A outra janela está com um diálogo aberto. Feche-o e tente de novo.".to_owned()),
        Delivery::AlreadyOpen => {
            let name = TABS.with_borrow(|tabs| tabs.get(index).map(Tab::name).unwrap_or_default());
            Some(format!("{name} já está aberto na outra janela. Salve ou descarte as alterações desta aba antes de mandá-la para lá."))
        }
        Delivery::Failed => Some("A outra janela não respondeu.".to_owned()),
    };
    if let Some(problem) = problem {
        message(ui.main, &format!("Não foi possível mandar a aba.\n\n{problem}"), MB_ICONWARNING);
        return;
    }
    let Some(index) = index_of(id) else {
        return;
    };
    let last = TABS.with_borrow(Vec::len) == 1;
    // Sem grupo, `remove` não guarda um grupo favorito como fechado: a aba não foi fechada.
    TABS.with_borrow_mut(|tabs| tabs[index].group = None);
    remove(ui, index);
    if last {
        send(ui.main, WM_CLOSE, 0, 0);
    }
}

/// Recebe uma aba mandada por outra janela. Ela entra no fim, ativa, e vai logo para o banco,
/// porque a outra janela já a esqueceu. Uma aba vazia e sem arquivo à mostra dá lugar a ela.
pub unsafe fn adopt(ui: Ui, mut saved: SavedTab) {
    if let Some(index) = saved.path.as_deref().and_then(|p| find_path(Path::new(p))).filter(|_| saved.content.is_none()) {
        activate(ui, index);
        return;
    }
    let pristine = active_is_pristine().then(active_id);
    saved.id = new_id();
    saved.group = None;
    let id = saved.id;
    let mut tab = Tab::from_saved(saved);
    tab.dirty = true;
    rearrange(|tabs| tabs.push(tab));
    activate(ui, index_of(id).unwrap_or(0));
    match pristine.and_then(index_of) {
        Some(index) => remove(ui, index),
        None => {
            layout(ui);
            session::persist(ui);
        }
    }
    SetFocus(ui.view());
}

/// Outra janela do app sob o mouse, onde uma aba arrastada pode ser solta.
unsafe fn window_under_mouse(ui: Ui) -> Option<HWND> {
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    let window = GetAncestor(WindowFromPoint(point), GA_ROOT);
    (!window.is_null() && window != ui.main && session::is_app_window(window)).then_some(window)
}

/// Durante o arrasto de uma aba: sobre outra janela do app, uma dica junto ao mouse diz para onde
/// a aba vai se for solta ali. `false` a esconde.
unsafe fn drop_hint(ui: Ui, on: bool) {
    let target = if on { window_under_mouse(ui) } else { None };
    let mut tip = DROP_TIP.get();
    if tip.is_null() {
        if target.is_none() {
            return;
        }
        let style = WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX;
        tip = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, null(), style, 0, 0, 0, 0, ui.main, null_mut(), null_mut(), null());
        theme::style_tooltip(tip);
        DROP_TIP.set(tip);
        let mut info = tool_info(ui);
        info.uFlags = TTF_TRACK | TTF_ABSOLUTE;
        info.lpszText = w!("").cast_mut();
        send(tip, TTM_ADDTOOLW, 0, (&raw const info) as LPARAM);
    }
    let info = tool_info(ui);
    let Some(target) = target else {
        DROP_TARGET.set(null_mut());
        send(tip, TTM_TRACKACTIVATE, 0, (&raw const info) as LPARAM);
        return;
    };
    if DROP_TARGET.replace(target) != target {
        let mut text = wide(&format!("Mover para: {}", session::window_title(target)));
        let info = TTTOOLINFOW { lpszText: text.as_mut_ptr(), ..info };
        send(tip, TTM_UPDATETIPTEXTW, 0, (&raw const info) as LPARAM);
    }
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    let (x, y) = (point.x + scale(ui, 16), point.y + scale(ui, 20));
    send(tip, TTM_TRACKPOSITION, 0, ((x & 0xFFFF) | ((y & 0xFFFF) << 16)) as LPARAM);
    send(tip, TTM_TRACKACTIVATE, 1, (&raw const info) as LPARAM);
}

/// A única ferramenta da dica de soltar.
unsafe fn tool_info(ui: Ui) -> TTTOOLINFOW {
    let mut info: TTTOOLINFOW = zeroed();
    info.cbSize = size_of::<TTTOOLINFOW>() as u32;
    info.hwnd = ui.main;
    info.uId = 1;
    info
}

// ---------- Grupos ----------

fn set_collapsed_flag(group: Option<i64>, collapsed: bool) {
    GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| Some(g.id) == group).for_each(|g| g.collapsed = collapsed));
}

/// Aba visível mais perto da indicada, primeiro à direita.
fn nearest_visible(index: usize) -> Option<usize> {
    let count = TABS.with_borrow(Vec::len);
    (1..count).flat_map(|k| [index.checked_add(k), index.checked_sub(k)]).flatten().filter(|&i| i < count).find(|&i| !hidden(i))
}

/// Depois de mudar grupos: a aba ativa não pode ficar escondida, a barra muda de tamanho e vai para o banco.
unsafe fn regrouped(ui: Ui) {
    if hidden(ACTIVE.get()) {
        if let Some(index) = nearest_visible(ACTIVE.get()) {
            activate(ui, index);
        }
    }
    layout(ui);
    reveal_active(ui);
    session::schedule(ui, 0);
}

unsafe fn set_collapsed(ui: Ui, group: i64, collapsed: bool) {
    set_collapsed_flag(Some(group), collapsed);
    regrouped(ui);
}

/// Cor ainda não usada por nenhum grupo; com todas em uso, recomeça.
fn free_color() -> usize {
    let used: Vec<usize> = GROUPS.with_borrow(|groups| groups.iter().map(|g| g.color).collect());
    (0..theme::GROUP_COLORS.len()).find(|c| !used.contains(c)).unwrap_or(used.len() % theme::GROUP_COLORS.len())
}

/// Pede o nome e cria um grupo com a aba.
unsafe fn new_group(ui: Ui, tab: i64) {
    let Some(name) = prompt::ask_text(ui, "Novo grupo", "Nome do grupo:", "") else {
        return;
    };
    let id = new_id();
    let color = free_color();
    GROUPS.with_borrow_mut(|groups| groups.push(Group {
        id,
        name,
        color,
        collapsed: false,
        favorite: false,
        listed: false,
        order: Vec::new(),
        rank: 0,
    }));
    move_tab(ui, tab, Some(id));
}

/// Põe a aba no fim de um grupo, ou a tira do grupo, deixando-a logo depois dele.
unsafe fn move_tab(ui: Ui, tab: i64, group: Option<i64>) {
    rearrange(|tabs| {
        let Some(from) = tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        let mut moving = tabs.remove(from);
        let anchor = group.or(moving.group);
        moving.group = group;
        let at = anchor.and_then(|g| tabs.iter().rposition(|t| t.group == Some(g))).map_or(from, |last| last + 1);
        tabs.insert(at, moving);
    });
    regrouped(ui);
}

unsafe fn rename_group(ui: Ui, group: i64) {
    let current = GROUPS.with_borrow(|groups| groups.iter().find(|g| g.id == group).map(|g| g.name.clone()));
    let Some(current) = current else {
        return;
    };
    if let Some(name) = prompt::ask_text(ui, "Renomear grupo", "Nome do grupo:", &current) {
        GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| g.id == group).for_each(|g| g.name = name.clone()));
        regrouped(ui);
    }
}

unsafe fn set_color(ui: Ui, group: i64, color: usize) {
    GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| g.id == group).for_each(|g| g.color = color));
    regrouped(ui);
}

/// Desfaz o grupo; as abas ficam, soltas.
unsafe fn ungroup(ui: Ui, group: i64) {
    rearrange(|tabs| tabs.iter_mut().filter(|t| t.group == Some(group)).for_each(|t| t.group = None));
    regrouped(ui);
}

/// Grupo favorito, como a barra lateral o mostra.
pub struct FavoriteGroup {
    pub id: i64,
    pub name: String,
    pub color: COLORREF,
    /// Aberto na barra lateral.
    pub listed: bool,
    pub rank: i64,
    /// Cada aba do grupo, na ordem da barra lateral.
    pub tabs: Vec<GroupTab>,
}

pub struct GroupTab {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
}

pub fn favorite_groups() -> Vec<FavoriteGroup> {
    let groups: Vec<(i64, String, usize, bool, Vec<i64>, i64)> = GROUPS.with_borrow(|groups| {
        let fields = |g: &Group| (g.id, g.name.clone(), g.color, g.listed, g.order.clone(), g.rank);
        groups.iter().filter(|g| g.favorite).map(fields).collect()
    });
    TABS.with_borrow(|tabs| {
        groups
            .into_iter()
            .map(|(id, name, color, listed, order, rank)| {
                let members: Vec<&Tab> = tabs.iter().filter(|t| t.group == Some(id)).collect();
                let ids: Vec<i64> = members.iter().map(|t| t.id).collect();
                let tabs = sidebar_order(&ids, &order)
                    .into_iter()
                    .filter_map(|tab| members.iter().find(|t| t.id == tab))
                    .map(|t| GroupTab { id: t.id, name: t.name(), path: t.path.clone() })
                    .collect();
                FavoriteGroup { id, name, color: theme::group_color(color), listed, rank, tabs }
            })
            .collect()
    })
}

/// Abas do grupo (na ordem da barra de abas) na ordem guardada para a barra lateral. As que não
/// estão nela, como as que acabaram de entrar no grupo, vão para o fim.
fn sidebar_order(strip: &[i64], order: &[i64]) -> Vec<i64> {
    let known = order.iter().copied().filter(|id| strip.contains(id));
    known.chain(strip.iter().copied().filter(|id| !order.contains(id))).collect()
}

/// Muda a posição dos grupos (id e nova posição) na barra lateral.
pub unsafe fn set_group_ranks(ui: Ui, ranks: &[(i64, i64)]) {
    GROUPS.with_borrow_mut(|groups| {
        for &(id, rank) in ranks {
            groups.iter_mut().filter(|g| g.id == id).for_each(|g| g.rank = rank);
        }
    });
    sidebar::refresh();
    session::schedule(ui, 0);
}

/// Arrastar entre blocos da barra lateral: põe a aba no grupo (no fim dele na barra de abas e na
/// posição `at` da barra lateral) ou, com `None`, a tira do grupo.
pub unsafe fn move_to_group(ui: Ui, tab: i64, group: Option<i64>, at: usize) {
    move_tab(ui, tab, group);
    if let Some(group) = group {
        let Some(current) = favorite_groups().into_iter().find(|g| g.id == group) else {
            return;
        };
        let mut order: Vec<i64> = current.tabs.iter().map(|t| t.id).filter(|&id| id != tab).collect();
        order.insert(at.min(order.len()), tab);
        GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| g.id == group).for_each(|g| g.order = order.clone()));
    }
    sidebar::refresh();
    session::schedule(ui, 0);
}

/// Arrastar na barra lateral: leva a aba do grupo da posição `from` para `to`, sem mexer na
/// barra de abas.
pub unsafe fn move_in_sidebar(ui: Ui, group: i64, from: usize, to: usize) {
    let Some(current) = favorite_groups().into_iter().find(|g| g.id == group) else {
        return;
    };
    let order = session::moved(current.tabs.iter().map(|t| t.id).collect(), from, to);
    GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| g.id == group).for_each(|g| g.order = order.clone()));
    sidebar::refresh();
    session::schedule(ui, 0);
}

/// Id da aba ativa.
pub fn active_id() -> i64 {
    TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map_or(0, |t| t.id))
}

/// Vai para a aba com este id (abrindo o grupo dela, se estiver recolhido).
pub unsafe fn go_to(ui: Ui, id: i64) {
    if let Some(index) = index_of(id) {
        activate(ui, index);
    }
}

/// Põe o grupo nos favoritos ou o tira. A estrela muda a largura da pílula.
pub unsafe fn set_group_favorite(ui: Ui, group: i64, on: bool) {
    // Um grupo que entra nos favoritos vai para depois dos outros grupos.
    let open = GROUPS.with_borrow(|groups| groups.iter().filter(|g| g.favorite).map(|g| g.rank).max());
    let closed = session::closed_groups().iter().map(|g| g.rank).max();
    let rank = open.max(closed).map_or(0, |r| r + 1);
    GROUPS.with_borrow_mut(|groups| {
        for g in groups.iter_mut().filter(|g| g.id == group && g.favorite != on) {
            g.favorite = on;
            g.rank = rank;
        }
    });
    layout(ui);
    session::schedule(ui, 0);
}

/// Abre ou fecha o grupo na barra lateral, sem mexer na barra de abas.
pub unsafe fn set_group_listed(ui: Ui, group: i64, listed: bool) {
    GROUPS.with_borrow_mut(|groups| groups.iter_mut().filter(|g| g.id == group).for_each(|g| g.listed = listed));
    sidebar::refresh();
    session::schedule(ui, 0);
}

/// Aba nova, vazia, no fim do grupo.
unsafe fn open_in_group(ui: Ui, group: i64) {
    let tab = Tab { group: Some(group), ..Tab::new() };
    let id = tab.id;
    rearrange(|tabs| {
        let at = tabs.iter().rposition(|t| t.group == Some(group)).map_or(tabs.len(), |last| last + 1);
        tabs.insert(at, tab);
    });
    activate(ui, index_of(id).unwrap_or(0));
    layout(ui);
    session::schedule(ui, 0);
}

/// Fecha as abas do grupo, perguntando sobre as não salvas. Para no primeiro "Cancelar".
unsafe fn close_group(ui: Ui, group: i64) {
    let (ids, paths): (Vec<i64>, Vec<Option<String>>) = TABS.with_borrow(|tabs| {
        let path = |t: &Tab| t.path.as_ref().and_then(|p| p.to_str()).map(Into::into);
        tabs.iter().filter(|t| t.group == Some(group)).map(|t| (t.id, path(t))).unzip()
    });
    // Enquanto fecha, o grupo deixa de ser favorito, para `remove` não guardá-lo só com a última aba.
    let favorite = set_favorite_flag(group, false);
    for id in ids {
        if let Some(index) = index_of(id) {
            if !close_tab(ui, index) {
                // "Cancelar": o grupo continua aberto.
                set_favorite_flag(group, favorite);
                return;
            }
        }
    }
    if favorite {
        set_favorite_flag(group, true);
        remember_group(group, paths.into_iter().flatten().collect());
        sidebar::refresh();
    }
}

/// Muda a marca de favorito sem mais nada e devolve a anterior.
fn set_favorite_flag(group: i64, on: bool) -> bool {
    GROUPS.with_borrow_mut(|groups| {
        groups.iter_mut().find(|g| g.id == group).map(|g| std::mem::replace(&mut g.favorite, on)).unwrap_or(false)
    })
}

/// Guarda um grupo favorito que está sendo fechado, para a barra lateral poder reabri-lo.
/// Só os arquivos salvos voltam; um grupo só de rascunhos não é guardado.
fn remember_group(group: i64, paths: Vec<String>) {
    let found =
        GROUPS.with_borrow(|groups| groups.iter().find(|g| g.id == group && g.favorite).map(|g| (g.name.clone(), g.color, g.rank)));
    if let (Some((name, color, rank)), false) = (found, paths.is_empty()) {
        session::add_closed_group(session::ClosedGroup { name, color, rank, paths });
        unsafe { sidebar::reload() };
    }
}

/// Reabre um grupo favorito fechado (índice em `session::closed_groups`), com os arquivos que
/// ainda existem. Um arquivo que já está aberto vem para o grupo.
pub unsafe fn reopen_group(ui: Ui, index: usize) {
    let Some(closed) = session::closed_groups().into_iter().nth(index) else {
        return;
    };
    let (found, missing): (Vec<PathBuf>, Vec<PathBuf>) = closed.paths.iter().map(PathBuf::from).partition(|p| p.exists());
    if found.is_empty() {
        let text = "Nenhum arquivo deste grupo foi encontrado.\n\nRemover o grupo dos favoritos?";
        if message(ui.main, text, MB_ICONQUESTION | MB_YESNO) == IDYES {
            session::remove_closed_group(index);
            sidebar::reload();
        }
        return;
    }
    let mut ids = Vec::new();
    for path in &found {
        open_path(ui, path);
        let id = active_id();
        if with(|tab| tab.path.as_deref().is_some_and(|p| session::same_path(p, path))) && !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return;
    }
    let id = new_id();
    let group = Group {
        id,
        name: closed.name,
        color: closed.color,
        collapsed: false,
        favorite: true,
        listed: true,
        order: Vec::new(),
        rank: closed.rank,
    };
    GROUPS.with_borrow_mut(|groups| groups.push(group));
    rearrange(|tabs| {
        // As abas vão para o grupo na ordem em que estavam nele.
        let mut moving: Vec<Tab> = Vec::new();
        for wanted in &ids {
            if let Some(at) = tabs.iter().position(|t| t.id == *wanted) {
                moving.push(tabs.remove(at));
            }
        }
        let at = tabs.len();
        for mut tab in moving.into_iter().rev() {
            tab.group = Some(id);
            tabs.insert(at, tab);
        }
    });
    session::remove_closed_group(index);
    sidebar::reload();
    regrouped(ui);
    if let Some(index) = ids.first().copied().and_then(index_of) {
        activate(ui, index);
    }
    if !missing.is_empty() {
        let list: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
        message(ui.main, &format!("Estes arquivos do grupo não foram encontrados:\n\n{}", list.join("\n")), MB_ICONINFORMATION);
    }
}

/// Texto da pílula de um grupo recolhido.
fn pill_label(name: &str, count: usize) -> String {
    match (name.is_empty(), count) {
        (true, 1) => "1 aba".to_owned(),
        (true, _) => format!("{count} abas"),
        (false, _) => format!("{name} ({count})"),
    }
}

/// Nome do grupo num menu: "&" é o sublinhado das teclas de acesso.
fn menu_label(name: &str) -> Vec<u16> {
    wide(&if name.is_empty() { "(sem nome)".to_owned() } else { name.replace('&', "&&") })
}

// IDs dos itens dos menus de botão direito das abas e dos grupos. Ficam acima dos comandos de
// `win.rs`: `update_menu` (WM_INITMENUPOPUP) desabilitaria ou marcaria os que coincidissem.
const NEW_GROUP: usize = 1000;
const LEAVE_GROUP: usize = 1001;
const CLOSE_TAB: usize = 1002;
const TOGGLE_GROUP: usize = 1003;
const RENAME_GROUP: usize = 1004;
const NEW_TAB_IN_GROUP: usize = 1005;
const UNGROUP: usize = 1006;
const CLOSE_GROUP: usize = 1007;
const FAVORITE: usize = 1008;
const FAVORITE_GROUP: usize = 1009;
/// + índice em `theme::GROUP_COLORS`.
const GROUP_COLOR: usize = 1100;
/// + índice na lista de grupos do menu.
const MOVE_TO_GROUP: usize = 1200;
const TO_NEW_WINDOW: usize = 1010;
/// + índice na lista de janelas do menu.
const MOVE_TO_WINDOW: usize = 1300;

/// Mostra o menu sob o mouse e devolve o item escolhido (0 se nenhum).
unsafe fn popup(ui: Ui, menu: HMENU, x: i32, y: i32) -> usize {
    let mut point = POINT { x, y: y + strip_top(ui) };
    ClientToScreen(ui.main, &mut point);
    let chosen = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, point.x, point.y, 0, ui.main, null());
    DestroyMenu(menu);
    chosen as usize
}

/// Botão direito numa aba.
unsafe fn tab_menu(ui: Ui, index: usize, x: i32, y: i32) {
    let (id, group, path) = TABS.with_borrow(|tabs| (tabs[index].id, tabs[index].group, tabs[index].path.clone()));
    let others: Vec<(i64, String)> =
        GROUPS.with_borrow(|groups| groups.iter().filter(|g| Some(g.id) != group).map(|g| (g.id, g.name.clone())).collect());
    let menu = CreatePopupMenu();
    // Só arquivos salvos podem ser favoritos: um rascunho não tem caminho para voltar.
    let favorite = path.as_deref().is_some_and(sidebar::is_favorite);
    let label = if favorite { w!("Remover dos favoritos") } else { w!("Adicionar aos favoritos") };
    AppendMenuW(menu, MF_STRING | if path.is_some() { MF_ENABLED } else { MF_GRAYED }, FAVORITE, label);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, NEW_GROUP, w!("Novo grupo com esta aba..."));
    if !others.is_empty() {
        let submenu = CreatePopupMenu();
        for (i, (_, name)) in others.iter().enumerate() {
            AppendMenuW(submenu, MF_STRING, MOVE_TO_GROUP + i, menu_label(name).as_ptr());
        }
        AppendMenuW(menu, MF_POPUP, submenu as usize, w!("Mover para o grupo"));
    }
    if group.is_some() {
        AppendMenuW(menu, MF_STRING, LEAVE_GROUP, w!("Tirar do grupo"));
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    let windows = session::other_windows(ui);
    if windows.is_empty() {
        AppendMenuW(menu, MF_STRING, TO_NEW_WINDOW, w!("Mover para nova janela"));
    } else {
        let submenu = CreatePopupMenu();
        for (i, (_, title)) in windows.iter().enumerate() {
            AppendMenuW(submenu, MF_STRING, MOVE_TO_WINDOW + i, menu_label(title).as_ptr());
        }
        AppendMenuW(submenu, MF_SEPARATOR, 0, null());
        AppendMenuW(submenu, MF_STRING, TO_NEW_WINDOW, w!("Nova janela"));
        AppendMenuW(menu, MF_POPUP, submenu as usize, w!("Mover para outra janela"));
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, CLOSE_TAB, w!("Fechar aba"));
    match popup(ui, menu, x, y) {
        FAVORITE => {
            if let Some(path) = &path {
                sidebar::set_favorite(ui, path, !favorite);
            }
        }
        NEW_GROUP => new_group(ui, id),
        LEAVE_GROUP => move_tab(ui, id, None),
        CLOSE_TAB => {
            if let Some(index) = index_of(id) {
                close(ui, index);
            }
        }
        TO_NEW_WINDOW => send_away(ui, id, None),
        chosen if (MOVE_TO_WINDOW..MOVE_TO_WINDOW + windows.len()).contains(&chosen) => {
            send_away(ui, id, Some(windows[chosen - MOVE_TO_WINDOW].0));
        }
        chosen if (MOVE_TO_GROUP..MOVE_TO_GROUP + others.len()).contains(&chosen) => {
            move_tab(ui, id, Some(others[chosen - MOVE_TO_GROUP].0));
        }
        _ => {}
    }
}

/// Botão direito no nome de um grupo ou na pílula.
unsafe fn group_menu(ui: Ui, group: i64, x: i32, y: i32) {
    let found = GROUPS.with_borrow(|groups| groups.iter().find(|g| g.id == group).map(|g| (g.collapsed, g.color, g.favorite)));
    let Some((collapsed, color, favorite)) = found else {
        return;
    };
    let menu = CreatePopupMenu();
    let label = if favorite { w!("Remover dos favoritos") } else { w!("Adicionar aos favoritos") };
    AppendMenuW(menu, MF_STRING, FAVORITE_GROUP, label);
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, TOGGLE_GROUP, if collapsed { w!("Expandir") } else { w!("Recolher") });
    AppendMenuW(menu, MF_STRING, RENAME_GROUP, w!("Renomear..."));
    let colors = CreatePopupMenu();
    for (i, (name, _, _)) in theme::GROUP_COLORS.iter().enumerate() {
        let check = if i == color { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(colors, MF_STRING | check, GROUP_COLOR + i, wide(name).as_ptr());
    }
    AppendMenuW(menu, MF_POPUP, colors as usize, w!("Cor"));
    AppendMenuW(menu, MF_STRING, NEW_TAB_IN_GROUP, w!("Nova aba no grupo"));
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, UNGROUP, w!("Desagrupar"));
    AppendMenuW(menu, MF_STRING, CLOSE_GROUP, w!("Fechar o grupo"));
    match popup(ui, menu, x, y) {
        FAVORITE_GROUP => set_group_favorite(ui, group, !favorite),
        TOGGLE_GROUP => set_collapsed(ui, group, !collapsed),
        RENAME_GROUP => rename_group(ui, group),
        NEW_TAB_IN_GROUP => open_in_group(ui, group),
        UNGROUP => ungroup(ui, group),
        CLOSE_GROUP => close_group(ui, group),
        chosen if (GROUP_COLOR..GROUP_COLOR + theme::GROUP_COLORS.len()).contains(&chosen) => {
            set_color(ui, group, chosen - GROUP_COLOR);
        }
        _ => {}
    }
}

// ---------- Barra de abas ----------

pub const ANIMATION_TIMER: usize = 4;

/// O que o botão esquerdo está segurando.
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Nothing,
    /// Distância entre o mouse e a borda esquerda da aba.
    Tab(i32),
    /// Grupo inteiro, pelo nome, pela pílula ou pela sua única aba. `grab`: distância entre o
    /// mouse e a borda esquerda do grupo. Pelo nome ou pela pílula, soltar sem mover abre ou recolhe.
    Group { id: i64, grab: i32, toggles: bool },
    /// Distância entre o mouse e a borda esquerda do marcador de rolagem.
    Thumb(i32),
    /// "×" da aba com este id.
    Close(i64),
    /// Botão de código/formatado da aba com este id.
    Toggle(i64),
    NewTab,
}

/// Coisa clicável na linha das abas.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Aba com este índice.
    Tab(usize),
    /// Grupo recolhido.
    Pill(i64),
}

/// Posição horizontal na barra, sem a rolagem.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    kind: Kind,
    left: i32,
    width: i32,
}

impl Item {
    fn right(&self) -> i32 {
        self.left + self.width
    }

    fn middle(&self) -> i32 {
        self.left + self.width / 2
    }

    fn contains(&self, x: i32) -> bool {
        (self.left..self.right()).contains(&x)
    }
}

/// Contorno de um grupo expandido, que engloba o nome, em cima, e as abas.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    group: i64,
    left: i32,
    right: i32,
}

/// Medidas fixas, em pixels: largura mínima e máxima das abas, espaço em volta de cada grupo
/// e entre o contorno e as abas.
#[derive(Clone, Copy)]
struct Sizes {
    min: i32,
    max: i32,
    margin: i32,
    pad: i32,
}

/// Onde fica cada coisa da barra.
#[derive(Debug, Default)]
struct Bar {
    /// Largura de cada aba.
    width: i32,
    items: Vec<Item>,
    frames: Vec<Frame>,
    total: i32,
}

impl Bar {
    fn item(&self, kind: Kind) -> Option<Item> {
        self.items.iter().copied().find(|i| i.kind == kind)
    }

    fn at(&self, x: i32) -> Option<Item> {
        self.items.iter().copied().find(|i| i.contains(x))
    }

    fn pill_at(&self, x: i32) -> Option<i64> {
        match self.at(x)?.kind {
            Kind::Pill(group) => Some(group),
            Kind::Tab(_) => None,
        }
    }

    fn frame(&self, group: i64) -> Option<Frame> {
        self.frames.iter().copied().find(|f| f.group == group)
    }

    fn frame_at(&self, x: i32) -> Option<Frame> {
        self.frames.iter().copied().find(|f| (f.left..f.right).contains(&x))
    }

    /// Começo e fim do grupo: o contorno, se expandido, ou a pílula.
    fn unit(&self, group: i64) -> Option<(i32, i32)> {
        self.frame(group).map(|f| (f.left, f.right)).or_else(|| self.item(Kind::Pill(group)).map(|i| (i.left, i.right())))
    }
}

/// Abas soltas, uma por bloco, e grupos inteiros, com os índices das abas de cada um.
fn blocks(slots: &[Option<i64>]) -> Vec<(Option<i64>, std::ops::Range<usize>)> {
    let mut blocks = Vec::new();
    let mut start = 0;
    while start < slots.len() {
        let group = slots[start];
        let mut end = start + 1;
        if group.is_some() {
            while end < slots.len() && slots[end] == group {
                end += 1;
            }
        }
        blocks.push((group, start..end));
        start = end;
    }
    blocks
}

/// Monta a barra. `pill` dá a largura da pílula dos grupos recolhidos, e `None` nos outros.
/// As abas encolhem até `sizes.min`; depois disso a barra rola.
fn arrange(slots: &[Option<i64>], pill: impl Fn(i64) -> Option<i32>, view: i32, sizes: Sizes) -> Bar {
    let Sizes { min, max, margin, pad } = sizes;
    let blocks = blocks(slots);
    let (mut tabs, mut fixed) = (0, 0);
    for (group, range) in &blocks {
        match group.map(&pill) {
            None => tabs += 1,
            Some(Some(width)) => fixed += width + 2 * margin,
            Some(None) => {
                tabs += range.len() as i32;
                fixed += 2 * (margin + pad);
            }
        }
    }
    let width = ((view - fixed) / tabs.max(1)).clamp(min, max);
    let mut bar = Bar { width, ..Bar::default() };
    let mut x = 0;
    for (group, range) in blocks {
        let Some(group) = group else {
            bar.items.push(Item { kind: Kind::Tab(range.start), left: x, width });
            x += width;
            continue;
        };
        x += margin;
        if let Some(pill) = pill(group) {
            bar.items.push(Item { kind: Kind::Pill(group), left: x, width: pill });
            x += pill;
        } else {
            let left = x;
            x += pad;
            for index in range {
                bar.items.push(Item { kind: Kind::Tab(index), left: x, width });
                x += width;
            }
            x += pad;
            bar.frames.push(Frame { group, left, right: x });
        }
        x += margin;
    }
    bar.total = x;
    bar
}

/// Um passo da aba arrastada, cuja borda esquerda o mouse pôs em `left`: para qual índice ela vai e
/// em que grupo fica. Troca com a vizinha quando a borda da frente passa do meio dela. Pelo centro da
/// aba: sai do grupo ao cruzar o contorno, entra num grupo ao chegar no contorno dele e passa por um
/// grupo recolhido depois do meio da pílula (antes disso, está sobre ela).
fn tab_step(bar: &Bar, slots: &[Option<i64>], dragged: usize, left: i32) -> Option<(usize, Option<i64>)> {
    let position = bar.items.iter().position(|i| i.kind == Kind::Tab(dragged))?;
    let me = bar.items[position];
    let group = slots[dragged];
    let (center, right) = (left + me.width / 2, left + me.width);
    if left > me.left {
        if let Some(g) = group {
            if span(slots, g)?.1 == dragged {
                return (center >= bar.frame(g)?.right).then_some((dragged, None));
            }
        }
        let next = bar.items.get(position + 1)?;
        match next.kind {
            Kind::Tab(other) if slots[other] == group => (right > next.middle()).then_some((other, group)),
            Kind::Tab(other) => {
                let joined = slots[other]?;
                (center >= bar.frame(joined)?.left).then_some((other - 1, Some(joined)))
            }
            Kind::Pill(pill) => (center > next.middle()).then_some((span(slots, pill)?.1, None)),
        }
    } else if left < me.left {
        if let Some(g) = group {
            if span(slots, g)?.0 == dragged {
                return (center < bar.frame(g)?.left).then_some((dragged, None));
            }
        }
        let previous = bar.items.get(position.checked_sub(1)?)?;
        match previous.kind {
            Kind::Tab(other) if slots[other] == group => (left < previous.middle()).then_some((other, group)),
            Kind::Tab(other) => {
                let joined = slots[other]?;
                (center < bar.frame(joined)?.right).then_some((other + 1, Some(joined)))
            }
            Kind::Pill(pill) => (center < previous.middle()).then_some((span(slots, pill)?.0, None)),
        }
    } else {
        None
    }
}

/// Um passo do grupo arrastado, cuja borda esquerda o mouse pôs em `left`: o novo índice da primeira
/// aba dele. Passa pela vizinha (aba solta, grupo ou pílula) quando a borda da frente chega ao meio dela.
fn group_step(bar: &Bar, slots: &[Option<i64>], group: i64, left: i32) -> Option<usize> {
    let (first, last) = span(slots, group)?;
    let (start, end) = bar.unit(group)?;
    let right = left + end - start;
    // Começo, fim e abas da vizinha que contém a aba `index`.
    let neighbor = |index: usize| -> Option<(i32, i32, usize, usize)> {
        match *slots.get(index)? {
            None => bar.item(Kind::Tab(index)).map(|i| (i.left, i.right(), index, index)),
            Some(other) => {
                let (start, end) = bar.unit(other)?;
                let (from, to) = span(slots, other)?;
                Some((start, end, from, to))
            }
        }
    };
    if left > start {
        let (other_start, other_end, _, to) = neighbor(last + 1)?;
        (right > (other_start + other_end) / 2).then_some(to - (last - first))
    } else if left < start {
        let (other_start, other_end, from, _) = neighbor(first.checked_sub(1)?)?;
        (left < (other_start + other_end) / 2).then_some(from)
    } else {
        None
    }
}

/// Medidas da barra, em pixels: uma linha para os nomes dos grupos (só quando há grupos), uma para
/// as abas e, só quando elas não cabem, a faixa de rolagem.
struct Strip {
    header_height: i32,
    tabs_height: i32,
    lane_height: i32,
    bar: Bar,
    /// Largura do espaço visível para as abas.
    view: i32,
    /// Botões "+" e "×".
    button: i32,
    /// Largura da janela, que é também a da faixa de rolagem.
    right: i32,
}

impl Strip {
    fn height(&self) -> i32 {
        self.header_height + self.tabs_height + self.lane_height
    }

    /// Começo e fim da linha das abas.
    fn row(&self) -> (i32, i32) {
        (self.header_height, self.header_height + self.tabs_height)
    }

    fn max_scroll(&self) -> f32 {
        (self.bar.total - self.view).max(0) as f32
    }

    /// Rolagem mais próxima de `scroll` que mostra a aba inteira (ou a pílula do grupo dela).
    fn revealing(&self, index: usize, slots: &[Option<i64>], scroll: f32) -> f32 {
        let pill = slots.get(index).copied().flatten().and_then(|g| self.bar.item(Kind::Pill(g)));
        let Some(item) = self.bar.item(Kind::Tab(index)).or(pill) else {
            return scroll.clamp(0.0, self.max_scroll());
        };
        scroll.max((item.right() - self.view) as f32).min(item.left as f32).clamp(0.0, self.max_scroll())
    }

    /// Posição e largura do marcador de rolagem.
    fn thumb(&self, scroll: f32) -> (i32, i32) {
        let length = (self.right * self.view / self.bar.total.max(1)).clamp(self.button.min(self.right), self.right);
        let room = (self.right - length) as f32;
        ((scroll / self.max_scroll().max(1.0) * room).round() as i32, length)
    }

    /// Rolagem que põe o marcador em `left`.
    fn scroll_for_thumb(&self, left: i32) -> f32 {
        let room = (self.right - self.thumb(0.0).1).max(1) as f32;
        (left as f32 / room * self.max_scroll()).clamp(0.0, self.max_scroll())
    }
}

/// Aproxima `current` de `target`, rápido no começo e devagar no fim.
fn approach(current: f32, target: f32, seconds: f32) -> f32 {
    let next = target + (current - target) * (-seconds / 0.06).exp();
    if (next - target).abs() < 0.5 { target } else { next }
}

/// Espaço da estrela de favorito antes do nome de um grupo, a 96 dpi.
const STAR_WIDTH: i32 = 17;

/// Largura das pílulas, medida com a fonte da barra.
unsafe fn pill_widths(ui: Ui, slots: &[Option<i64>]) -> Vec<(i64, i32)> {
    let pills: Vec<(i64, String, bool)> = GROUPS.with_borrow(|groups| {
        let count = |id| slots.iter().filter(|&&g| g == Some(id)).count();
        groups.iter().filter(|g| g.collapsed).map(|g| (g.id, pill_label(&g.name, count(g.id)), g.favorite)).collect()
    });
    if pills.is_empty() {
        return Vec::new();
    }
    let dc = GetDC(ui.main);
    let font = super::status_font(ui);
    let old = SelectObject(dc, font);
    let widths = pills
        .into_iter()
        .map(|(id, label, favorite)| {
            let units: Vec<u16> = label.encode_utf16().collect();
            let mut size: SIZE = zeroed();
            GetTextExtentPoint32W(dc, units.as_ptr(), units.len() as i32, &mut size);
            let star = if favorite { STAR_WIDTH } else { 0 };
            (id, (size.cx + scale(ui, 24 + star)).clamp(scale(ui, 48), scale(ui, 220 + star)))
        })
        .collect();
    SelectObject(dc, old);
    DeleteObject(font);
    ReleaseDC(ui.main, dc);
    widths
}

unsafe fn strip(ui: Ui) -> Strip {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let slots = slots();
    let pills = pill_widths(ui, &slots);
    let button = scale(ui, 32);
    let view = (client.right - button).max(1);
    let sizes = Sizes { min: scale(ui, 90), max: scale(ui, 200), margin: scale(ui, 4), pad: scale(ui, 3) };
    let bar = arrange(&slots, |g| pills.iter().find(|p| p.0 == g).map(|p| p.1), view, sizes);
    let header_height = if slots.iter().any(Option::is_some) { scale(ui, 18) } else { 0 };
    let lane_height = if bar.total > view { scale(ui, 10) } else { 0 };
    let strip = Strip { header_height, tabs_height: scale(ui, 32), lane_height, bar, view, button, right: client.right };
    // Fechar abas ou alargar a janela pode deixar a rolagem além do fim.
    SCROLL.set(SCROLL.get().clamp(0.0, strip.max_scroll()));
    TARGET.set(TARGET.get().clamp(0.0, strip.max_scroll()));
    strip
}

pub unsafe fn strip_height(ui: Ui) -> i32 {
    strip(ui).height()
}

/// Onde a barra de abas começa: logo abaixo da barra do caminho. Dentro deste arquivo, as
/// coordenadas verticais contam daqui.
fn strip_top(ui: Ui) -> i32 {
    pathbar::height(ui)
}

/// Onde a barra de abas termina, a partir do topo da janela.
pub unsafe fn bottom(ui: Ui) -> i32 {
    strip_top(ui) + strip_height(ui)
}

unsafe fn redraw(ui: Ui, strip: &Strip) {
    let rect = RECT { left: 0, top: strip_top(ui), right: strip.right, bottom: strip_top(ui) + strip.height() };
    InvalidateRect(ui.main, &rect, 0);
}

/// Rola a barra na hora, sem animação.
unsafe fn jump_to(ui: Ui, strip: &Strip, scroll: f32) {
    let scroll = scroll.clamp(0.0, strip.max_scroll());
    SCROLL.set(scroll);
    TARGET.set(scroll);
    redraw(ui, strip);
}

/// Rola a barra com animação, a não ser que o Windows esteja com animações desligadas.
unsafe fn scroll_to(ui: Ui, strip: &Strip, scroll: f32) {
    let mut animate: i32 = 1;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0);
    if animate == 0 || IsWindowVisible(ui.main) == 0 {
        jump_to(ui, strip, scroll);
        return;
    }
    TARGET.set(scroll.clamp(0.0, strip.max_scroll()));
    start_animation(ui);
}

unsafe fn start_animation(ui: Ui) {
    if LAST_FRAME.get().is_none() {
        LAST_FRAME.set(Some(Instant::now()));
        SetTimer(ui.main, ANIMATION_TIMER, USER_TIMER_MINIMUM, None);
    }
}

/// Uma aba ou um grupo está sendo arrastado.
fn dragging() -> bool {
    matches!(DRAG.get(), Drag::Tab(_) | Drag::Group { .. })
}

/// Um quadro da rolagem.
pub unsafe fn animate(ui: Ui) {
    let now = Instant::now();
    let seconds = LAST_FRAME.replace(Some(now)).map_or(0.0, |last| (now - last).as_secs_f32()).min(0.1);
    let strip = strip(ui);
    let dragging = dragging();
    if dragging {
        // Segurar a aba perto da borda continua rolando.
        let (x, edge) = (DRAG_X.get(), strip.button / 2);
        let direction = (x > strip.view - edge) as i32 - (x < edge) as i32;
        let step = direction as f32 * strip.bar.width as f32 * 6.0 * seconds;
        TARGET.set((TARGET.get() + step).clamp(0.0, strip.max_scroll()));
        drag_tab(ui);
    }
    SCROLL.set(approach(SCROLL.get(), TARGET.get(), seconds));
    redraw(ui, &strip);
    if SCROLL.get() == TARGET.get() && !dragging {
        LAST_FRAME.set(None);
        KillTimer(ui.main, ANIMATION_TIMER);
    }
}

unsafe fn reveal_active(ui: Ui) {
    let strip = strip(ui);
    scroll_to(ui, &strip, strip.revealing(ACTIVE.get(), &slots(), TARGET.get()));
}

/// A janela mudou de tamanho: acompanha sem animar.
pub unsafe fn resized(ui: Ui) {
    let strip = strip(ui);
    jump_to(ui, &strip, strip.revealing(ACTIVE.get(), &slots(), TARGET.get()));
}

/// Retângulo de cantos arredondados: só o contorno, ou preenchido.
unsafe fn rounded(dc: HDC, rect: &RECT, line: COLORREF, fill: Option<COLORREF>, radius: i32) {
    let old_pen = SelectObject(dc, GetStockObject(DC_PEN));
    SetDCPenColor(dc, line);
    let brush = match fill {
        Some(color) => {
            SetDCBrushColor(dc, color);
            GetStockObject(DC_BRUSH)
        }
        None => GetStockObject(NULL_BRUSH),
    };
    let old_brush = SelectObject(dc, brush);
    RoundRect(dc, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
}

pub unsafe fn paint(ui: Ui, dc: HDC) {
    let strip = strip(ui);
    let scroll = SCROLL.get();
    let offset = scroll.round() as i32;
    let colors = theme::colors();
    let height = strip.height();
    let (top, bottom) = strip.row();
    let bounds = RECT { left: 0, top, right: strip.right, bottom };
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, strip.right.max(1), height);
    let old_bitmap = SelectObject(memory, bitmap);
    let old_font = SelectObject(memory, GetCurrentObject(dc, OBJ_FONT as u32));
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &RECT { top: 0, bottom: height, ..bounds }, colors.bar);
    let text = |label: &str, mut rect: RECT, color: COLORREF, align: u32| {
        SetTextColor(memory, color);
        let flags = align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        DrawTextW(memory, wide(label).as_ptr(), -1, &mut rect, flags);
    };
    // Ícones de olho (ver formatado) e de código, da fonte de símbolos do Windows.
    let icons = CreateFontW(
        -scale(ui, 13), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0,
        w!("Segoe MDL2 Assets"),
    );
    let labels = labels();
    let slots = slots();
    let groups: Vec<(i64, String, COLORREF, bool)> = GROUPS
        .with_borrow(|groups| groups.iter().map(|g| (g.id, g.name.clone(), theme::group_color(g.color), g.favorite)).collect());
    let star = |rect: RECT, color: COLORREF| {
        let old = SelectObject(memory, icons);
        text("\u{E735}", rect, color, DT_LEFT);
        SelectObject(memory, old);
    };
    let group = |id: i64| groups.iter().find(|g| g.0 == id);
    let radius = scale(ui, 10);
    // Abas cortadas pela borda não podem invadir o "+".
    let saved = SaveDC(memory);
    IntersectClipRect(memory, 0, 0, strip.view, bottom);
    for item in &strip.bar.items {
        let left = item.left - offset;
        let rect = RECT { left, right: left + item.width, ..bounds };
        if rect.right <= 0 || left >= strip.view {
            continue;
        }
        match item.kind {
            Kind::Tab(index) => {
                let Label { name, modified, preview, favorite } = &labels[index];
                let active = index == ACTIVE.get();
                if active {
                    theme::fill(memory, &rect, colors.background);
                }
                theme::fill(memory, &RECT { left: rect.right - 1, ..rect }, colors.line);
                let color = if active { colors.text } else { colors.bar_text };
                let name = if *modified { format!("*{name}") } else { name.clone() };
                let close = rect.right - strip.button * 3 / 4;
                let mut name_end = close;
                if let Some(preview) = preview {
                    name_end = close - strip.button * 3 / 4;
                    let old = SelectObject(memory, icons);
                    let icon = if *preview { "\u{E943}" } else { "\u{E890}" };
                    text(icon, RECT { left: name_end, right: close, ..rect }, color, DT_CENTER);
                    SelectObject(memory, old);
                }
                let mut name_start = left + scale(ui, 10);
                if *favorite {
                    let star = RECT { left: name_start - scale(ui, 2), right: name_start + scale(ui, 14), ..rect };
                    let old = SelectObject(memory, icons);
                    text("\u{E735}", star, theme::star(), DT_CENTER);
                    SelectObject(memory, old);
                    name_start = star.right + scale(ui, 3);
                }
                text(&name, RECT { left: name_start, right: name_end, ..rect }, color, DT_LEFT);
                text("×", RECT { left: close, ..rect }, color, DT_CENTER);
            }
            Kind::Pill(id) => {
                let Some((_, name, color, favorite)) = group(id) else {
                    continue;
                };
                let inset = scale(ui, 5);
                let pill = RECT { top: top + inset, bottom: bottom - inset, ..rect };
                rounded(memory, &pill, *color, Some(*color), radius);
                if HOVER.get() == Some(id) {
                    // A aba arrastada cairia neste grupo.
                    let ring = scale(ui, 2);
                    let outer =
                        RECT { left: pill.left - ring, top: pill.top - ring, right: pill.right + ring, bottom: pill.bottom + ring };
                    rounded(memory, &outer, colors.text, None, radius + ring);
                }
                let count = slots.iter().filter(|&&g| g == Some(id)).count();
                let padding = scale(ui, 8);
                let mut label = RECT { left: pill.left + padding, right: pill.right - padding, ..pill };
                let over = theme::text_over(*color);
                if *favorite {
                    // Estrela e nome centralizados juntos.
                    let units: Vec<u16> = pill_label(name, count).encode_utf16().collect();
                    let mut size: SIZE = zeroed();
                    GetTextExtentPoint32W(memory, units.as_ptr(), units.len() as i32, &mut size);
                    let room = label.right - label.left;
                    let used = (scale(ui, STAR_WIDTH) + size.cx).min(room);
                    label.left += (room - used) / 2;
                    star(RECT { right: label.left + scale(ui, STAR_WIDTH), ..label }, over);
                    label.left += scale(ui, STAR_WIDTH);
                    text(&pill_label(name, count), label, over, DT_LEFT);
                } else {
                    text(&pill_label(name, count), label, over, DT_CENTER);
                }
            }
        }
    }
    // Contorno e nome dos grupos expandidos, por cima das abas.
    for frame in &strip.bar.frames {
        let Some((_, name, color, favorite)) = group(frame.group) else {
            continue;
        };
        let rect = RECT { left: frame.left - offset, top: scale(ui, 2), right: frame.right - offset, bottom };
        if rect.right <= 0 || rect.left >= strip.view {
            continue;
        }
        rounded(memory, &rect, *color, None, radius);
        let padding = scale(ui, 10);
        let mut label = RECT { left: rect.left + padding, right: rect.right - padding, top: rect.top, bottom: top };
        if *favorite {
            star(RECT { right: label.left + scale(ui, STAR_WIDTH), ..label }, theme::star());
            label.left += scale(ui, STAR_WIDTH);
        }
        text(name, label, *color, DT_LEFT);
    }
    RestoreDC(memory, saved);
    DeleteObject(icons);
    let left = strip.bar.total.min(strip.view);
    text("+", RECT { left, right: left + strip.button, ..bounds }, colors.bar_text, DT_CENTER);
    if strip.lane_height > 0 {
        let (left, length) = strip.thumb(scroll);
        let margin = strip.lane_height / 4;
        let thumb = RECT { left, right: left + length, top: bottom + margin, bottom: height - margin };
        theme::fill(memory, &thumb, colors.disabled);
    }
    BitBlt(dc, 0, strip_top(ui), strip.right, height, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(bitmap);
    DeleteDC(memory);
}

// ---------- Mouse na barra ----------

/// Roda ou touchpad sobre a barra: só rola, sem trocar de aba. Tratada no loop de mensagens
/// porque, conforme a configuração do Windows, ela vai para o editor, que tem o foco.
pub unsafe fn wheel(ui: Ui, msg: &MSG) -> bool {
    if !matches!(msg.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) || IsWindowEnabled(ui.main) == 0 {
        return false;
    }
    let mut point = POINT { x: msg.lParam as i16 as i32, y: (msg.lParam >> 16) as i16 as i32 };
    if WindowFromPoint(point) != ui.main {
        return false;
    }
    ScreenToClient(ui.main, &mut point);
    let strip = strip(ui);
    if !(0..strip.height()).contains(&(point.y - strip_top(ui))) {
        return false;
    }
    let delta = (msg.wParam >> 16) as i16 as f32 / 120.0;
    let right = if msg.message == WM_MOUSEHWHEEL { delta } else { -delta };
    scroll_to(ui, &strip, TARGET.get() + right * strip.bar.width as f32 * 1.5);
    true
}

/// Leva a aba ativa, ou o grupo arrastado, para perto do mouse, um passo por vez. Usa a rolagem
/// de destino, e não a do quadro atual: senão a animação que revela a aba clicada já a tiraria do lugar.
unsafe fn drag_tab(ui: Ui) {
    let height = strip_height(ui);
    let mut moved = false;
    // Um salto grande do mouse passa por várias vizinhas.
    for _ in 0..256 {
        let strip = strip(ui);
        let slots = slots();
        let x = DRAG_X.get() + TARGET.get().round() as i32;
        let step = match DRAG.get() {
            Drag::Tab(grab) => {
                HOVER.set(strip.bar.pill_at(x - grab + strip.bar.width / 2));
                tab_step(&strip.bar, &slots, ACTIVE.get(), x - grab).map(|(to, group)| {
                    let from = ACTIVE.get();
                    rearrange(|tabs| {
                        let mut tab = tabs.remove(from);
                        tab.group = group;
                        tabs.insert(to, tab);
                    });
                })
            }
            Drag::Group { id, grab, .. } => {
                let Some((first, last)) = span(&slots, id) else {
                    break;
                };
                group_step(&strip.bar, &slots, id, x - grab).map(|to| {
                    rearrange(|tabs| {
                        let block: Vec<Tab> = tabs.drain(first..=last).collect();
                        tabs.splice(to..to, block);
                    });
                })
            }
            _ => None,
        };
        if step.is_none() {
            break;
        }
        moved = true;
    }
    if moved {
        MOVED.set(true);
        // A ordem das abas dos grupos favoritos também está na barra lateral.
        sidebar::refresh();
        if strip_height(ui) != height {
            layout(ui);
        }
        update_title(ui);
        session::schedule(ui, 0);
    }
    redraw(ui, &strip(ui));
}

/// O mouse foi solto ou outra janela tomou o controle dele.
pub unsafe fn cancel_drag(ui: Ui) {
    DRAG.set(Drag::Nothing);
    HOVER.set(None);
    drop_hint(ui, false);
}

/// Põe a dica sobre a aba ou o grupo sob o mouse, ou a tira. Só refaz a dica quando o texto ou o
/// lugar mudam, porque refazer a esconde.
unsafe fn set_tip(ui: Ui, tip: Option<(String, RECT)>) {
    let key = tip.as_ref().map(|(text, r)| (text.clone(), [r.left, r.top, r.right, r.bottom]));
    if TIP_ON.with_borrow(|on| *on == key) {
        return;
    }
    TIP_ON.set(key);
    super::hover_tip(&TIP, ui.main, tip.as_ref().map(|(text, rect)| (*rect, text.as_str())));
}

/// O mouse saiu da janela.
pub unsafe fn mouse_left(ui: Ui) {
    set_tip(ui, None);
}

/// O tema mudou.
pub unsafe fn restyle() {
    if !TIP.get().is_null() {
        theme::style_tooltip(TIP.get());
    }
}

/// Clique troca, arrastar reordena, "×" ou botão do meio fecha, "+" abre, faixa de baixo rola.
/// Nas abas de Markdown, o ícone ao lado do "×" alterna entre código e formatado.
/// Clique no nome de um grupo ou na pílula abre ou recolhe o grupo; arrastar o move.
/// Botão direito no "+" oferece criar uma aba de Markdown; numa aba ou num grupo, mostra o menu dele.
pub unsafe fn mouse(ui: Ui, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32 - strip_top(ui));
    let strip = strip(ui);
    let (top, bottom) = strip.row();
    let on_tabs = (top..bottom).contains(&y);
    let content = x + SCROLL.get().round() as i32;
    let inside = x >= 0 && x < strip.view;
    let item = strip.bar.at(content).filter(|_| inside && on_tabs);
    let index = item.and_then(|i| match i.kind {
        Kind::Tab(index) => Some(index),
        Kind::Pill(_) => None,
    });
    let index = index.filter(|&index| index < TABS.with_borrow(Vec::len));
    let pill = item.and_then(|i| match i.kind {
        Kind::Pill(group) => Some(group),
        Kind::Tab(_) => None,
    });
    let header = strip.bar.frame_at(content).filter(|_| inside && (0..top).contains(&y)).map(|f| f.group);
    let group = pill.or(header);
    let id = index.map(|index| TABS.with_borrow(|tabs| tabs[index].id));
    let from_right = item.filter(|_| index.is_some()).map_or(i32::MAX, |i| i.right() - content);
    let on_close = from_right <= strip.button * 3 / 4;
    let markdown = index.is_some_and(|i| TABS.with_borrow(|tabs| tabs[i].is_markdown()));
    let on_toggle = markdown && !on_close && from_right <= strip.button * 3 / 2;
    let plus = strip.bar.total.min(strip.view);
    let on_plus = on_tabs && (plus..plus + strip.button).contains(&x);
    if msg != WM_MOUSEMOVE || DRAG.get() != Drag::Nothing {
        set_tip(ui, None);
    } else {
        // Dica com o caminho da aba (ou o nome, sem arquivo) ou o nome do grupo, que podem não caber.
        let offset = SCROLL.get().round() as i32;
        let area = |left: i32, right: i32, top: i32, bottom: i32| RECT {
            left: (left - offset).max(0),
            top: top + strip_top(ui),
            right: (right - offset).min(strip.view),
            bottom: bottom + strip_top(ui),
        };
        let group_name = |id: i64| GROUPS.with_borrow(|groups| groups.iter().find(|g| g.id == id).map(|g| g.name.clone()));
        let tip = if let (Some(index), Some(item)) = (index, item) {
            let text = TABS.with_borrow(|tabs| tabs[index].path.as_ref().map_or_else(|| tabs[index].name(), |p| p.display().to_string()));
            Some((text, area(item.left, item.right(), top, bottom)))
        } else if let (Some(group), Some(item)) = (pill, item) {
            let count = slots().iter().filter(|&&g| g == Some(group)).count();
            group_name(group).map(|name| (pill_label(&name, count), area(item.left, item.right(), top, bottom)))
        } else if let Some(group) = header {
            let frame = strip.bar.frame(group);
            group_name(group).filter(|name| !name.is_empty()).zip(frame).map(|(name, f)| (name, area(f.left, f.right, 0, top)))
        } else {
            None
        };
        set_tip(ui, tip);
    }
    match msg {
        WM_LBUTTONDOWN => {
            let drag = match (index, id, group) {
                (Some(_), Some(id), _) if on_close => Drag::Close(id),
                (Some(_), Some(id), _) if on_toggle => Drag::Toggle(id),
                (Some(index), _, _) => {
                    let left = item.map_or(0, |i| i.left);
                    let slots = slots();
                    // A única aba de um grupo leva o grupo junto: arrastá-la para fora o desfaria.
                    let alone = slots[index].filter(|&g| span(&slots, g).is_some_and(|(first, last)| first == last));
                    let frame = alone.and_then(|g| strip.bar.frame(g));
                    activate(ui, index);
                    let target = x + TARGET.get().round() as i32;
                    match frame {
                        Some(frame) => Drag::Group { id: frame.group, grab: target - frame.left, toggles: false },
                        None => Drag::Tab(target - left),
                    }
                }
                (None, _, Some(group)) => {
                    let left = strip.bar.unit(group).map_or(0, |unit| unit.0);
                    Drag::Group { id: group, grab: x + TARGET.get().round() as i32 - left, toggles: true }
                }
                _ if on_plus => Drag::NewTab,
                _ if y >= bottom && y < bottom + strip.lane_height => {
                    let (left, length) = strip.thumb(SCROLL.get());
                    // Fora do marcador, ele vem para baixo do mouse.
                    let grab = if (left..left + length).contains(&x) { x - left } else { length / 2 };
                    jump_to(ui, &strip, strip.scroll_for_thumb(x - grab));
                    Drag::Thumb(grab)
                }
                _ => return,
            };
            SetCapture(ui.main);
            DRAG_X.set(x);
            DRAG_START.set(x);
            MOVED.set(false);
            DRAG.set(drag);
            if dragging() && strip.lane_height > 0 {
                start_animation(ui);
            }
        }
        WM_MOUSEMOVE if DRAG.get() != Drag::Nothing => {
            if wparam & MK_LBUTTON == 0 {
                ReleaseCapture();
                return;
            }
            DRAG_X.set(x);
            if (x - DRAG_START.get()).abs() > scale(ui, 4) {
                MOVED.set(true);
            }
            match DRAG.get() {
                Drag::Tab(_) => {
                    drag_tab(ui);
                    drop_hint(ui, MOVED.get());
                }
                Drag::Group { .. } => drag_tab(ui),
                Drag::Thumb(grab) => jump_to(ui, &strip, strip.scroll_for_thumb(x - grab)),
                _ => {}
            }
        }
        WM_LBUTTONUP => {
            let drag = DRAG.replace(Drag::Nothing);
            let hover = HOVER.replace(None);
            ReleaseCapture();
            drop_hint(ui, false);
            match (drag, index) {
                (Drag::Close(pressed), Some(index)) if on_close && id == Some(pressed) => close(ui, index),
                (Drag::Toggle(pressed), Some(index)) if on_toggle && id == Some(pressed) => {
                    if index != ACTIVE.get() {
                        activate(ui, index);
                    }
                    toggle_preview(ui);
                }
                (Drag::NewTab, _) if on_plus => open_blank(ui),
                // Aba solta sobre um grupo recolhido: entra nele.
                (Drag::Tab(_), _) if hover.is_some() => move_tab(ui, with(|tab| tab.id), hover),
                // Aba solta sobre outra janela do app: vai para lá.
                (Drag::Tab(_), _) if MOVED.get() => {
                    if let Some(window) = window_under_mouse(ui) {
                        send_away(ui, with(|tab| tab.id), Some(window));
                    }
                }
                (Drag::Group { id, toggles: true, .. }, _) if !MOVED.get() && group == Some(id) => {
                    set_collapsed(ui, id, !is_collapsed(Some(id)));
                }
                _ => {}
            }
            if hover.is_some() {
                redraw(ui, &strip);
            }
        }
        WM_MBUTTONUP => {
            if let Some(index) = index {
                close(ui, index);
            }
        }
        // Botão direito no "+": escolher o tipo da aba nova.
        WM_RBUTTONUP if on_plus => {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, super::NEW as usize, w!("Nova aba\tCtrl+N"));
            AppendMenuW(menu, MF_STRING, super::NEW_MARKDOWN as usize, w!("Novo arquivo .md"));
            let mut point = POINT { x, y: y + strip_top(ui) };
            ClientToScreen(ui.main, &mut point);
            TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, 0, ui.main, null());
            DestroyMenu(menu);
        }
        WM_RBUTTONUP => {
            if let Some(index) = index {
                tab_menu(ui, index, x, y);
            } else if let Some(group) = group {
                group_menu(ui, group, x, y);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: Sizes = Sizes { min: 90, max: 200, margin: 4, pad: 3 };

    /// Barra de 800 pixels; os grupos em `collapsed` viram pílulas de 60.
    fn bar_of(slots: &[Option<i64>], collapsed: &[i64]) -> Bar {
        arrange(slots, |g| collapsed.contains(&g).then_some(60), 800, SIZES)
    }

    fn strip_of(count: usize) -> Strip {
        let bar = bar_of(&vec![None; count], &[]);
        Strip { header_height: 0, tabs_height: 32, lane_height: 10, bar, view: 800, button: 32, right: 832 }
    }

    #[test]
    fn tabs_shrink_then_scroll() {
        assert_eq!(bar_of(&[], &[]).width, 200);
        assert_eq!(strip_of(8).bar.width, 100);
        assert_eq!(strip_of(20).bar.width, 90);
        assert_eq!(strip_of(8).max_scroll(), 0.0);
        assert_eq!(strip_of(20).max_scroll(), 1000.0);
    }

    #[test]
    fn groups_take_room_around_their_tabs() {
        // Aba solta, grupo 7 com duas abas, grupo 9 recolhido.
        let slots = [None, Some(7), Some(7), Some(9), Some(9)];
        let bar = arrange(&slots, |g| (g == 9).then_some(60), 500, SIZES);
        // 500 menos o contorno do 7 (2 × (4 + 3)) e a pílula do 9 (60 + 2 × 4), por 3 abas visíveis.
        assert_eq!(bar.width, (500 - 14 - 68) / 3);
        let w = bar.width;
        let kinds: Vec<Kind> = bar.items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [Kind::Tab(0), Kind::Tab(1), Kind::Tab(2), Kind::Pill(9)]);
        assert_eq!(bar.item(Kind::Tab(1)).unwrap().left, w + 4 + 3);
        assert_eq!(bar.frames, [Frame { group: 7, left: w + 4, right: w + 4 + 3 + 2 * w + 3 }]);
        assert_eq!(bar.item(Kind::Pill(9)).unwrap().left, bar.frames[0].right + 8);
        assert_eq!(bar.total, bar.frames[0].right + 4 + 4 + 60 + 4);
        assert_eq!(bar.unit(9), Some((bar.total - 64, bar.total - 4)));
        assert_eq!(bar.pill_at(bar.total - 10), Some(9));
        assert_eq!(bar.frame_at(w + 5).map(|f| f.group), Some(7));
    }

    #[test]
    fn group_members_are_kept_together() {
        assert_eq!(gather(&[Some(1), None, Some(2), Some(1), None, Some(2)]), [0, 3, 1, 2, 5, 4]);
        assert_eq!(gather(&[None, None]), [0, 1]);
        assert_eq!(blocks(&[None, Some(1), Some(1), None]), [(None, 0..1), (Some(1), 1..3), (None, 3..4)]);
    }

    #[test]
    fn dragged_tab_swaps_then_enters_and_leaves_groups() {
        let slots = [None, None, Some(7), Some(7)];
        let bar = bar_of(&slots, &[]);
        let (w, half) = (bar.width, bar.width / 2);
        let tab = |i| bar.item(Kind::Tab(i)).unwrap();
        // A borda da frente passou do meio da vizinha solta: troca.
        assert_eq!(tab_step(&bar, &slots, 0, tab(1).middle() - w + 1), Some((1, None)));
        assert_eq!(tab_step(&bar, &slots, 0, tab(1).middle() - w), None);
        // O centro chegou no contorno do grupo: entra como primeira aba dele.
        let frame = bar.frame(7).unwrap();
        assert_eq!(tab_step(&bar, &slots, 1, frame.left - half), Some((1, Some(7))));
        assert_eq!(tab_step(&bar, &slots, 1, frame.left - half - 1), None);
        // Dentro do grupo, troca com a vizinha do grupo.
        assert_eq!(tab_step(&bar, &slots, 3, tab(2).middle() - 1), Some((2, Some(7))));
        // A primeira do grupo sai ao cruzar o contorno pela esquerda; a última, pela direita.
        assert_eq!(tab_step(&bar, &slots, 2, frame.left - half - 1), Some((2, None)));
        assert_eq!(tab_step(&bar, &slots, 2, frame.left - half), None);
        assert_eq!(tab_step(&bar, &slots, 3, frame.right - half), Some((3, None)));
        assert_eq!(tab_step(&bar, &slots, 3, frame.right - half - 1), None);
    }

    #[test]
    fn dragged_tab_enters_a_group_from_the_right() {
        let slots = [Some(7), Some(7), None];
        let bar = bar_of(&slots, &[]);
        let (frame, half) = (bar.frame(7).unwrap(), bar.width / 2);
        assert_eq!(tab_step(&bar, &slots, 2, frame.right - half - 1), Some((2, Some(7))));
        assert_eq!(tab_step(&bar, &slots, 2, frame.right - half), None);
    }

    #[test]
    fn dragged_tab_passes_collapsed_groups_after_the_middle() {
        let slots = [None, Some(9), Some(9), None];
        let bar = bar_of(&slots, &[9]);
        let (pill, half) = (bar.item(Kind::Pill(9)).unwrap(), bar.width / 2);
        // Antes do meio, a aba está sobre a pílula: soltar ali a põe no grupo.
        assert_eq!(tab_step(&bar, &slots, 0, pill.middle() - 1 - half), None);
        assert_eq!(bar.pill_at(pill.middle() - 1), Some(9));
        assert_eq!(tab_step(&bar, &slots, 0, pill.middle() + 1 - half), Some((2, None)));
        assert_eq!(tab_step(&bar, &slots, 3, pill.middle() - 1 - half), Some((1, None)));
    }

    #[test]
    fn dragged_group_passes_its_neighbors_whole() {
        let slots = [Some(7), Some(7), None, Some(9), Some(9), Some(9)];
        let bar = bar_of(&slots, &[9]);
        let tab = bar.item(Kind::Tab(2)).unwrap();
        let frame = bar.frame(7).unwrap();
        let width = frame.right - frame.left;
        // A borda direita do 7 passou do meio da aba solta: a primeira aba dele passa a ser a 1.
        assert_eq!(group_step(&bar, &slots, 7, tab.middle() - width + 1), Some(1));
        assert_eq!(group_step(&bar, &slots, 7, tab.middle() - width), None);
        // O grupo 9, recolhido, vai para antes da aba solta.
        assert_eq!(group_step(&bar, &slots, 9, tab.middle() - 1), Some(2));
        // Na ponta não há para onde ir.
        assert_eq!(group_step(&bar, &slots, 7, -100), None);
        assert_eq!(group_step(&bar, &slots, 9, 10_000), None);

        // Um grupo passa por outro inteiro, mesmo sendo mais largo que ele.
        let slots = [Some(7), Some(7), Some(9), Some(9), Some(9), None];
        let bar = bar_of(&slots, &[9]);
        let frame = bar.frame(7).unwrap();
        assert_eq!(group_step(&bar, &slots, 9, (frame.left + frame.right) / 2 - 1), Some(0));
        let pill = bar.item(Kind::Pill(9)).unwrap();
        assert_eq!(group_step(&bar, &slots, 7, pill.middle() + 1 - width), Some(3));
        assert_eq!(group_step(&bar, &slots, 7, pill.middle() - width), None);
    }

    #[test]
    fn revealing_scrolls_only_as_needed() {
        let strip = strip_of(20);
        let none = vec![None; 20];
        assert_eq!(strip.revealing(0, &none, 500.0), 0.0);
        assert_eq!(strip.revealing(19, &none, 0.0), 1000.0);
        assert_eq!(strip.revealing(10, &none, 500.0), 500.0);
        assert_eq!(strip.revealing(5, &none, 500.0), 450.0);
        // Durante a abertura a janela muda de tamanho antes de haver abas.
        assert_eq!(strip_of(0).revealing(0, &[], 0.0), 0.0);
    }

    #[test]
    fn thumb_covers_the_whole_lane() {
        let strip = strip_of(20);
        let (left, length) = strip.thumb(1000.0);
        assert_eq!((strip.thumb(0.0).0, left + length), (0, strip.right));
        assert_eq!(strip.scroll_for_thumb(left), 1000.0);
        assert_eq!(strip.scroll_for_thumb(-50), 0.0);
    }

    #[test]
    fn animation_reaches_the_target() {
        let mut position = 0.0;
        let frames = (0..100).take_while(|_| {
            let next = approach(position, 135.0, 0.016);
            assert!(next > position && next <= 135.0);
            position = next;
            position != 135.0
        });
        assert!(frames.count() < 30);
    }

    #[test]
    fn collapsed_groups_show_name_and_count() {
        assert_eq!(pill_label("Ideias", 3), "Ideias (3)");
        assert_eq!(sidebar_order(&[1, 2, 3, 4], &[3, 9, 1]), [3, 1, 2, 4]);
        assert_eq!(sidebar_order(&[1, 2], &[]), [1, 2]);
        assert_eq!(pill_label("", 1), "1 aba");
        assert_eq!(pill_label("", 2), "2 abas");
    }

    #[test]
    fn untitled_tabs_are_named_after_the_first_line() {
        let named = |text: &str| Tab { title: title_of(text), ..Tab::new() };
        assert_eq!(named("\n  \n\tLista: pão/leite?\nfim").name(), "Lista: pão/leite?");
        assert_eq!(named("\n  \n\tLista: pão/leite?\nfim").suggested_file_name().unwrap(), "Lista pãoleite.txt");
        assert_eq!(named(" \n").name(), "Sem título");
        assert_eq!(named("...").suggested_file_name(), None);
        assert_eq!(title_of(&"é".repeat(100)).chars().count(), 40);
        assert_eq!(title_of("\n## Ideias da semana\n"), "Ideias da semana");
        assert_eq!(title_of("#hashtag"), "#hashtag");
        let markdown = Tab { title: title_of("# Plano"), markdown: true, ..Tab::new() };
        assert_eq!(markdown.suggested_file_name().unwrap(), "Plano.md");
        assert_eq!(Tab { markdown: true, ..Tab::new() }.name(), "Sem título.md");
    }

    #[test]
    fn network_paths_are_not_polled() {
        assert!(is_local(&std::env::temp_dir()));
        assert!(!is_local(Path::new(r"\\servidor\pasta\a.txt")));
    }
}
