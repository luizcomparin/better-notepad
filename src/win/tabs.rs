//! Abas: cada uma tem seu editor, criado só quando ela é aberta pela primeira vez.

use super::drop;
use super::editor::{self, Range};
use super::highlight;
use super::preview;
use super::session;
use super::theme;
use super::{confirm_discard, layout, message, scale, send, update_title, wide, Ui, WRAPPED};
use crate::document::{self, Format, Stamp};
use crate::markdown;
use crate::scintilla::{SCI_DOCLINEFROMVISIBLE, SCI_GETFIRSTVISIBLELINE, SCI_GETLINECOUNT};
use crate::store::{Arrangement, Place, SavedTab};
use std::cell::{Cell, RefCell};
use std::io;
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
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

struct Label {
    name: String,
    /// Tem alterações não salvas.
    modified: bool,
    /// Só nas abas de Markdown: se estão mostrando o texto formatado.
    preview: Option<bool>,
}

unsafe fn labels() -> Vec<Label> {
    let tabs: Vec<_> = TABS.with_borrow(|tabs| {
        let drafted = |t: &Tab| t.pending.as_ref().is_some_and(|p| p.content.is_some());
        tabs.iter().map(|t| (t.name(), t.edit, drafted(t), t.is_markdown().then_some(t.preview))).collect()
    });
    let modified = |edit: HWND| !edit.is_null() && unsafe { editor::is_modified(edit) };
    let label = |(name, edit, drafted, preview)| Label { name, modified: drafted || modified(edit), preview };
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
    drop::install(ui.main, edit);
    theme::style_editor(edit);
    editor::set_wrap(edit, WRAPPED.get());
    edit
}

pub unsafe fn activate(ui: Ui, index: usize) {
    let (id, mut edit, pending) = TABS.with_borrow_mut(|tabs| {
        let tab = &mut tabs[index];
        (tab.id, tab.edit, tab.pending.take())
    });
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
    layout(ui);
    session::persist(ui);
}

/// Fecha a aba, oferecendo salvar. Fechar a última fecha a janela.
pub unsafe fn close(ui: Ui, index: usize) {
    let labels = labels();
    if labels[index].modified {
        activate(ui, index);
        if !confirm_discard(ui) {
            return;
        }
    }
    remember_closed(index);
    remove(ui, index);
    if labels.len() == 1 {
        send(ui.main, WM_CLOSE, 0, 0);
    }
}

/// Guarda a aba para Ctrl+Shift+T, com o texto que o usuário escolheu não salvar.
unsafe fn remember_closed(index: usize) {
    let (edit, saved) = TABS.with_borrow(|tabs| (tabs[index].edit, saved_tab(&tabs[index])));
    let pending = TABS.with_borrow(|tabs| tabs[index].pending.clone());
    let mut tab = pending.unwrap_or(saved);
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
    let mut restored = Tab::from_saved(tab);
    restored.dirty = true;
    let index = TABS.with_borrow_mut(|tabs| {
        let index = index.min(tabs.len());
        tabs.insert(index, restored);
        index
    });
    activate(ui, index);
    session::schedule(ui, 0);
}

pub unsafe fn close_active(ui: Ui) {
    close(ui, ACTIVE.get());
}

pub unsafe fn cycle(ui: Ui, forward: bool) {
    let count = TABS.with_borrow(Vec::len);
    activate(ui, (ACTIVE.get() + if forward { 1 } else { count - 1 }) % count);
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

/// Carrega a lista de abas do banco, sem abrir nenhuma. Devolve a que estava ativa.
pub fn load_saved(saved: Vec<SavedTab>) -> Option<usize> {
    // Abas vazias não valem a pena trazer de volta.
    let saved: Vec<_> = saved.into_iter().filter(|s| s.path.is_some() || s.content.is_some()).collect();
    let active = saved.iter().rposition(|s| s.active).or(saved.len().checked_sub(1));
    TABS.set(saved.into_iter().map(Tab::from_saved).collect());
    active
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
    }
}

/// O que precisa ir para o banco: abas alteradas e a ordem de todas.
pub unsafe fn snapshot() -> (Vec<SavedTab>, Arrangement) {
    let tabs: Vec<(HWND, bool, SavedTab)> =
        TABS.with_borrow(|tabs| tabs.iter().map(|t| (t.edit, t.dirty, saved_tab(t))).collect());
    let active = TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map_or(0, |t| t.id));
    let mut arrangement = Arrangement { tabs: Vec::new(), active };
    let mut changed = Vec::new();
    for (edit, dirty, mut tab) in tabs {
        if !edit.is_null() {
            tab.caret = editor::selection(edit).start as i32;
        }
        arrangement.tabs.push(Place { id: tab.id, caret: tab.caret, preview: tab.preview });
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

// ---------- Barra de abas ----------

pub const ANIMATION_TIMER: usize = 4;

/// O que o botão esquerdo está segurando.
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Nothing,
    /// Distância entre o mouse e a borda esquerda da aba.
    Tab(i32),
    /// Distância entre o mouse e a borda esquerda do marcador de rolagem.
    Thumb(i32),
    /// "×" da aba com este id.
    Close(i64),
    /// Botão de código/formatado da aba com este id.
    Toggle(i64),
    NewTab,
}

/// Medidas da barra, em pixels. A faixa de rolagem só existe quando as abas não cabem.
#[derive(Clone, Copy)]
struct Strip {
    tabs_height: i32,
    lane_height: i32,
    /// Largura de cada aba, de todas juntas e do espaço visível para elas.
    width: i32,
    total: i32,
    view: i32,
    /// Botões "+" e "×".
    button: i32,
    /// Largura da janela, que é também a da faixa de rolagem.
    right: i32,
}

impl Strip {
    fn max_scroll(&self) -> f32 {
        (self.total - self.view).max(0) as f32
    }

    /// Rolagem mais próxima de `scroll` que mostra a aba inteira.
    fn revealing(&self, index: usize, scroll: f32) -> f32 {
        let left = index as i32 * self.width;
        scroll.max((left + self.width - self.view) as f32).min(left as f32).clamp(0.0, self.max_scroll())
    }

    /// Posição e largura do marcador de rolagem.
    fn thumb(&self, scroll: f32) -> (i32, i32) {
        let length = (self.right * self.view / self.total.max(1)).clamp(self.button.min(self.right), self.right);
        let room = (self.right - length) as f32;
        ((scroll / self.max_scroll().max(1.0) * room).round() as i32, length)
    }

    /// Rolagem que põe o marcador em `left`.
    fn scroll_for_thumb(&self, left: i32) -> f32 {
        let room = (self.right - self.thumb(0.0).1).max(1) as f32;
        (left as f32 / room * self.max_scroll()).clamp(0.0, self.max_scroll())
    }
}

/// As abas encolhem até `min`; depois disso a barra rola.
fn tab_width(count: usize, view: i32, min: i32, max: i32) -> i32 {
    (view / count.max(1) as i32).clamp(min, max)
}

/// Aproxima `current` de `target`, rápido no começo e devagar no fim.
fn approach(current: f32, target: f32, seconds: f32) -> f32 {
    let next = target + (current - target) * (-seconds / 0.06).exp();
    if (next - target).abs() < 0.5 { target } else { next }
}

unsafe fn strip(ui: Ui) -> Strip {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let count = TABS.with_borrow(Vec::len);
    let button = scale(ui, 32);
    let view = (client.right - button).max(1);
    let width = tab_width(count, view, scale(ui, 90), scale(ui, 200));
    let total = count as i32 * width;
    let lane_height = if total > view { scale(ui, 10) } else { 0 };
    let strip = Strip { tabs_height: scale(ui, 32), lane_height, width, total, view, button, right: client.right };
    // Fechar abas ou alargar a janela pode deixar a rolagem além do fim.
    SCROLL.set(SCROLL.get().clamp(0.0, strip.max_scroll()));
    TARGET.set(TARGET.get().clamp(0.0, strip.max_scroll()));
    strip
}

pub unsafe fn strip_height(ui: Ui) -> i32 {
    let strip = strip(ui);
    strip.tabs_height + strip.lane_height
}

unsafe fn redraw(ui: Ui, strip: &Strip) {
    let rect = RECT { left: 0, top: 0, right: strip.right, bottom: strip.tabs_height + strip.lane_height };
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

/// Um quadro da rolagem.
pub unsafe fn animate(ui: Ui) {
    let now = Instant::now();
    let seconds = LAST_FRAME.replace(Some(now)).map_or(0.0, |last| (now - last).as_secs_f32()).min(0.1);
    let strip = strip(ui);
    let dragging = matches!(DRAG.get(), Drag::Tab(_));
    if dragging {
        // Segurar a aba perto da borda continua rolando.
        let (x, edge) = (DRAG_X.get(), strip.button / 2);
        let direction = (x > strip.view - edge) as i32 - (x < edge) as i32;
        let step = direction as f32 * strip.width as f32 * 6.0 * seconds;
        TARGET.set((TARGET.get() + step).clamp(0.0, strip.max_scroll()));
        drag_tab(ui, &strip);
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
    scroll_to(ui, &strip, strip.revealing(ACTIVE.get(), TARGET.get()));
}

/// A janela mudou de tamanho: acompanha sem animar.
pub unsafe fn resized(ui: Ui) {
    let strip = strip(ui);
    jump_to(ui, &strip, strip.revealing(ACTIVE.get(), TARGET.get()));
}

pub unsafe fn paint(ui: Ui, dc: HDC) {
    let strip = strip(ui);
    let scroll = SCROLL.get();
    let offset = scroll.round() as i32;
    let colors = theme::colors();
    let height = strip.tabs_height + strip.lane_height;
    let bounds = RECT { left: 0, top: 0, right: strip.right, bottom: strip.tabs_height };
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, strip.right.max(1), height);
    let old_bitmap = SelectObject(memory, bitmap);
    let old_font = SelectObject(memory, GetCurrentObject(dc, OBJ_FONT as u32));
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &RECT { bottom: height, ..bounds }, colors.bar);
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
    // Abas cortadas pela borda não podem invadir o "+".
    let saved = SaveDC(memory);
    IntersectClipRect(memory, 0, 0, strip.view, strip.tabs_height);
    for (index, Label { name, modified, preview }) in labels().into_iter().enumerate() {
        let left = index as i32 * strip.width - offset;
        let rect = RECT { left, right: left + strip.width, ..bounds };
        if rect.right <= 0 || left >= strip.view {
            continue;
        }
        let active = index == ACTIVE.get();
        if active {
            theme::fill(memory, &rect, colors.background);
        }
        theme::fill(memory, &RECT { left: rect.right - 1, ..rect }, colors.line);
        let color = if active { colors.text } else { colors.bar_text };
        let name = if modified { format!("*{name}") } else { name };
        let close = rect.right - strip.button * 3 / 4;
        let mut name_end = close;
        if let Some(preview) = preview {
            name_end = close - strip.button * 3 / 4;
            let old = SelectObject(memory, icons);
            let icon = if preview { "\u{E943}" } else { "\u{E890}" };
            text(icon, RECT { left: name_end, right: close, ..rect }, color, DT_CENTER);
            SelectObject(memory, old);
        }
        text(&name, RECT { left: left + scale(ui, 10), right: name_end, ..rect }, color, DT_LEFT);
        text("×", RECT { left: close, ..rect }, color, DT_CENTER);
    }
    RestoreDC(memory, saved);
    DeleteObject(icons);
    let left = strip.total.min(strip.view);
    text("+", RECT { left, right: left + strip.button, ..bounds }, colors.bar_text, DT_CENTER);
    if strip.lane_height > 0 {
        let (left, length) = strip.thumb(scroll);
        let margin = strip.lane_height / 4;
        let thumb = RECT { left, right: left + length, top: strip.tabs_height + margin, bottom: height - margin };
        theme::fill(memory, &thumb, colors.disabled);
    }
    BitBlt(dc, 0, 0, strip.right, height, memory, 0, 0, SRCCOPY);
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
    if !(0..strip.tabs_height + strip.lane_height).contains(&point.y) {
        return false;
    }
    let delta = (msg.wParam >> 16) as i16 as f32 / 120.0;
    let right = if msg.message == WM_MOUSEHWHEEL { delta } else { -delta };
    scroll_to(ui, &strip, TARGET.get() + right * strip.width as f32 * 1.5);
    true
}

/// Leva a aba ativa para perto do mouse. Usa a rolagem de destino, e não a do quadro atual:
/// senão a animação que revela a aba clicada já a tiraria do lugar.
unsafe fn drag_tab(ui: Ui, strip: &Strip) {
    let Drag::Tab(grab) = DRAG.get() else {
        return;
    };
    let left = (DRAG_X.get() - grab) as f32 + TARGET.get();
    let last = TABS.with_borrow(Vec::len) - 1;
    let (from, to) = (ACTIVE.get(), ((left / strip.width as f32).round().max(0.0) as usize).min(last));
    if from != to {
        TABS.with_borrow_mut(|tabs| {
            let tab = tabs.remove(from);
            tabs.insert(to, tab);
        });
        ACTIVE.set(to);
        update_title(ui);
        session::schedule(ui, 0);
    }
}

/// O mouse foi solto ou outra janela tomou o controle dele.
pub fn cancel_drag() {
    DRAG.set(Drag::Nothing);
}

/// Clique troca, arrastar reordena, "×" ou botão do meio fecha, "+" abre, faixa de baixo rola.
/// Nas abas de Markdown, o ícone ao lado do "×" alterna entre código e formatado.
/// Botão direito no "+" oferece criar uma aba de Markdown.
pub unsafe fn mouse(ui: Ui, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    let strip = strip(ui);
    let on_tabs = (0..strip.tabs_height).contains(&y);
    let content = x + SCROLL.get().round() as i32;
    let index = (on_tabs && x >= 0 && x < strip.view.min(strip.total)).then(|| (content / strip.width) as usize);
    let index = index.filter(|&index| index < TABS.with_borrow(Vec::len));
    let id = index.map(|index| TABS.with_borrow(|tabs| tabs[index].id));
    let from_right = index.map_or(i32::MAX, |i| (i as i32 + 1) * strip.width - content);
    let on_close = from_right <= strip.button * 3 / 4;
    let markdown = index.is_some_and(|i| TABS.with_borrow(|tabs| tabs[i].is_markdown()));
    let on_toggle = markdown && !on_close && from_right <= strip.button * 3 / 2;
    let plus = strip.total.min(strip.view);
    let on_plus = on_tabs && (plus..plus + strip.button).contains(&x);
    match msg {
        WM_LBUTTONDOWN => {
            let drag = match (index, id) {
                (Some(_), Some(id)) if on_close => Drag::Close(id),
                (Some(_), Some(id)) if on_toggle => Drag::Toggle(id),
                (Some(index), _) => {
                    let grab = index as i32 * strip.width;
                    activate(ui, index);
                    Drag::Tab(x + TARGET.get().round() as i32 - grab)
                }
                _ if on_plus => Drag::NewTab,
                _ if y >= strip.tabs_height && y < strip.tabs_height + strip.lane_height => {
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
            DRAG.set(drag);
            if matches!(drag, Drag::Tab(_)) && strip.lane_height > 0 {
                start_animation(ui);
            }
        }
        WM_MOUSEMOVE if DRAG.get() != Drag::Nothing => {
            if wparam & MK_LBUTTON == 0 {
                ReleaseCapture();
                return;
            }
            DRAG_X.set(x);
            match DRAG.get() {
                Drag::Tab(_) => drag_tab(ui, &strip),
                Drag::Thumb(grab) => jump_to(ui, &strip, strip.scroll_for_thumb(x - grab)),
                _ => {}
            }
        }
        WM_LBUTTONUP => {
            let drag = DRAG.replace(Drag::Nothing);
            ReleaseCapture();
            match (drag, index) {
                (Drag::Close(pressed), Some(index)) if on_close && id == Some(pressed) => close(ui, index),
                (Drag::Toggle(pressed), Some(index)) if on_toggle && id == Some(pressed) => {
                    if index != ACTIVE.get() {
                        activate(ui, index);
                    }
                    toggle_preview(ui);
                }
                (Drag::NewTab, _) if on_plus => open_blank(ui),
                _ => {}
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
            let mut point = POINT { x, y };
            ClientToScreen(ui.main, &mut point);
            TrackPopupMenu(menu, TPM_RIGHTBUTTON, point.x, point.y, 0, ui.main, null());
            DestroyMenu(menu);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_of(count: i32) -> Strip {
        let width = tab_width(count as usize, 800, 90, 200);
        Strip { tabs_height: 32, lane_height: 10, width, total: count * width, view: 800, button: 32, right: 832 }
    }

    #[test]
    fn tabs_shrink_then_scroll() {
        assert_eq!(tab_width(0, 800, 90, 200), 200);
        assert_eq!(tab_width(8, 800, 90, 200), 100);
        assert_eq!(tab_width(20, 800, 90, 200), 90);
        assert_eq!(strip_of(8).max_scroll(), 0.0);
        assert_eq!(strip_of(20).max_scroll(), 1000.0);
    }

    #[test]
    fn revealing_scrolls_only_as_needed() {
        let strip = strip_of(20);
        assert_eq!(strip.revealing(0, 500.0), 0.0);
        assert_eq!(strip.revealing(19, 0.0), 1000.0);
        assert_eq!(strip.revealing(10, 500.0), 500.0);
        assert_eq!(strip.revealing(5, 500.0), 450.0);
        // Durante a abertura a janela muda de tamanho antes de haver abas.
        assert_eq!(strip_of(0).revealing(0, 0.0), 0.0);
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
