//! Abas: cada uma tem seu editor, criado só quando ela é aberta pela primeira vez.

use super::editor;
use super::session;
use super::theme;
use super::{confirm_discard, layout, message, scale, send, update_title, wide, Ui, FONT, WRAPPED, ZOOM};
use crate::document::{self, Format, Stamp};
use crate::richedit::*;
use crate::store::{Arrangement, SavedTab};
use std::cell::{Cell, RefCell};
use std::io;
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::{EM_GETMODIFY, EM_SETMODIFY};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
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
}

thread_local! {
    static TABS: RefCell<Vec<Tab>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: Cell<usize> = const { Cell::new(0) };
    static EDIT: Cell<HWND> = const { Cell::new(null_mut()) };
    static CREATED: Cell<i64> = const { Cell::new(0) };
}

impl Tab {
    fn new() -> Tab {
        CREATED.set(CREATED.get() + 1);
        Tab {
            id: session::first_tab_id() + CREATED.get(),
            edit: null_mut(),
            pending: None,
            path: None,
            format: Format::default(),
            stamp: None,
            dirty: true,
        }
    }

    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| "Sem título".to_owned(), |name| name.to_string_lossy().into_owned())
    }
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

/// Para cada aba: nome e se tem alterações não salvas.
unsafe fn labels() -> Vec<(String, bool)> {
    let tabs: Vec<_> = TABS.with_borrow(|tabs| {
        let drafted = |t: &Tab| t.pending.as_ref().is_some_and(|p| p.content.is_some());
        tabs.iter().map(|t| (t.name(), t.edit, drafted(t))).collect()
    });
    let modified = |edit: HWND| !edit.is_null() && unsafe { send(edit, EM_GETMODIFY, 0, 0) } != 0;
    tabs.into_iter().map(|(name, edit, drafted)| (name, drafted || modified(edit))).collect()
}

/// O conteúdo da aba ativa mudou: grava no banco daqui a pouco.
pub unsafe fn touch(ui: Ui) {
    with(|tab| tab.dirty = true);
    update_title(ui);
    session::schedule(ui, editor::length(EDIT.get()));
}

// ---------- Abrir, trocar e fechar ----------

unsafe fn create_editor(ui: Ui) -> HWND {
    let edit = editor::create(ui.main, WS_CHILD);
    theme::style_editor(edit, &FONT.get());
    editor::set_wrap(edit, WRAPPED.get());
    send(edit, EM_SETZOOM, ZOOM.get() as usize, 100);
    send(edit, EM_SETEVENTMASK, 0, (ENM_CHANGE | ENM_SELCHANGE) as isize);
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
        if let Err(e) = restore(ui, saved) {
            let name = with(|tab| tab.path.as_ref().map_or_else(String::new, |p| p.display().to_string()));
            message(ui.main, &format!("Não foi possível reabrir {name}.\n\n{e}"), MB_ICONWARNING);
            if let Some(index) = index_of(id) {
                remove(ui, index);
            }
            return;
        }
    }
    layout(ui);
    ShowWindow(edit, SW_SHOW);
    for other in edits() {
        if other != edit {
            ShowWindow(other, SW_HIDE);
        }
    }
    SetFocus(edit);
    update_title(ui);
}

/// Preenche a aba ativa com o que estava guardado no banco.
unsafe fn restore(ui: Ui, saved: SavedTab) -> io::Result<()> {
    let path = with(|tab| tab.path.clone());
    match (saved.content, path) {
        (Some(content), _) => {
            editor::set_text(EDIT.get(), &content);
            send(EDIT.get(), EM_SETMODIFY, 1, 0);
        }
        (None, Some(path)) => match read(ui, &path) {
            // Caminho novo, que ainda não tinha sido salvo.
            Err(e) if e.kind() == io::ErrorKind::NotFound && saved.stamp.is_none() => {}
            result => result?,
        },
        (None, None) => {}
    }
    editor::select(EDIT.get(), CHARRANGE { cpMin: saved.caret, cpMax: saved.caret });
    Ok(())
}

/// Lê o arquivo para dentro da aba ativa.
unsafe fn read(ui: Ui, path: &Path) -> io::Result<()> {
    let stamp = document::stamp(path);
    let (text, format) = document::read_file(path)?;
    with(|tab| {
        tab.path = Some(path.to_owned());
        tab.format = format;
        tab.stamp = stamp;
    });
    editor::set_text(EDIT.get(), &text);
    // O RichEdit troca alguns caracteres raros (U+2028, U+2029, BEL).
    if editor::get_text(EDIT.get()) != text {
        let warning = "Este arquivo tem caracteres especiais que o editor não preserva. Se você salvar, eles serão alterados.";
        message(ui.main, warning, MB_ICONWARNING);
    }
    Ok(())
}

pub unsafe fn open_blank(ui: Ui) {
    let index = TABS.with_borrow_mut(|tabs| {
        tabs.push(Tab::new());
        tabs.len() - 1
    });
    activate(ui, index);
    session::schedule(ui, 0);
}

/// Aba vazia e sem arquivo, que pode ser reaproveitada.
unsafe fn active_is_pristine() -> bool {
    let edit = EDIT.get();
    !edit.is_null() && with(|tab| tab.path.is_none()) && send(edit, EM_GETMODIFY, 0, 0) == 0 && editor::length(edit) == 0
}

/// Abre o arquivo numa aba, ou vai para a que já o mostra. Um caminho que não existe só é criado ao salvar.
pub unsafe fn open_path(ui: Ui, path: &Path) {
    let key = |path: &Path| path.to_string_lossy().to_lowercase();
    let wanted = key(path);
    let open = TABS.with_borrow(|tabs| tabs.iter().position(|t| t.path.as_deref().map(key).as_ref() == Some(&wanted)));
    if let Some(index) = open {
        activate(ui, index);
        return;
    }
    let previous = TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map(|t| t.id));
    let reused = active_is_pristine();
    if !reused {
        open_blank(ui);
    }
    match read(ui, path) {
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
        Ok(()) => {}
    }
    touch(ui);
}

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
        DestroyWindow(tab.edit);
    }
    layout(ui);
    session::persist(ui);
}

/// Fecha a aba, oferecendo salvar. Fechar a última fecha a janela.
pub unsafe fn close(ui: Ui, index: usize) {
    let labels = labels();
    if labels[index].1 {
        activate(ui, index);
        if !confirm_discard(ui) {
            return;
        }
    }
    remove(ui, index);
    if labels.len() == 1 {
        send(ui.main, WM_CLOSE, 0, 0);
    }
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
    for (index, (_, modified)) in labels().into_iter().enumerate() {
        if modified {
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
    let tabs = saved.into_iter().map(|saved| Tab {
        id: saved.id,
        edit: null_mut(),
        path: saved.path.as_ref().map(PathBuf::from),
        format: saved.format,
        stamp: saved.stamp,
        dirty: false,
        pending: Some(saved),
    });
    TABS.set(tabs.collect());
    active
}

/// O que precisa ir para o banco: abas alteradas e a ordem de todas.
pub unsafe fn snapshot() -> (Vec<SavedTab>, Arrangement) {
    let tabs: Vec<(HWND, bool, SavedTab)> = TABS.with_borrow(|tabs| {
        let save = |t: &Tab| SavedTab {
            id: t.id,
            path: t.path.as_ref().and_then(|p| p.to_str()).map(Into::into),
            format: t.format,
            stamp: t.stamp,
            content: None,
            caret: t.pending.as_ref().map_or(0, |p| p.caret),
            active: false,
        };
        tabs.iter().map(|t| (t.edit, t.dirty, save(t))).collect()
    });
    let active = TABS.with_borrow(|tabs| tabs.get(ACTIVE.get()).map_or(0, |t| t.id));
    let mut arrangement = Arrangement { tabs: Vec::new(), active };
    let mut changed = Vec::new();
    for (edit, dirty, mut tab) in tabs {
        if !edit.is_null() {
            tab.caret = editor::selection(edit).cpMin;
        }
        arrangement.tabs.push((tab.id, tab.caret));
        if dirty && !edit.is_null() {
            if send(edit, EM_GETMODIFY, 0, 0) != 0 {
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

struct Strip {
    height: i32,
    /// Primeira aba visível, quantas cabem e a largura de cada uma.
    first: usize,
    shown: usize,
    width: i32,
    button: i32,
}

/// As abas encolhem até `min`; depois disso a barra rola para manter a ativa visível.
fn arrange(count: usize, active: usize, available: i32, min: i32, max: i32) -> (usize, usize, i32) {
    let width = (available / count.max(1) as i32).clamp(min, max);
    let shown = ((available / width).max(1) as usize).min(count);
    ((active + 1).saturating_sub(shown), shown, width)
}

pub fn strip_height(ui: Ui) -> i32 {
    scale(ui, 32)
}

unsafe fn strip(ui: Ui) -> Strip {
    let mut client: RECT = zeroed();
    GetClientRect(ui.main, &mut client);
    let button = scale(ui, 32);
    let count = TABS.with_borrow(Vec::len);
    let (first, shown, width) = arrange(count, ACTIVE.get(), client.right - button, scale(ui, 90), scale(ui, 200));
    Strip { height: strip_height(ui), first, shown, width, button }
}

pub unsafe fn paint(ui: Ui, dc: HDC, right: i32) {
    let strip = strip(ui);
    let colors = theme::colors();
    let bounds = RECT { left: 0, top: 0, right, bottom: strip.height };
    // Desenha fora da tela e copia, para não piscar.
    let memory = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, right.max(1), strip.height);
    let old_bitmap = SelectObject(memory, bitmap);
    let old_font = SelectObject(memory, GetCurrentObject(dc, OBJ_FONT as u32));
    SetBkMode(memory, TRANSPARENT as i32);
    theme::fill(memory, &bounds, colors.bar);
    let text = |label: &str, mut rect: RECT, color: COLORREF, align: u32| {
        SetTextColor(memory, color);
        let flags = align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        DrawTextW(memory, wide(label).as_ptr(), -1, &mut rect, flags);
    };
    let labels = labels();
    for (slot, (name, modified)) in labels.iter().skip(strip.first).take(strip.shown).enumerate() {
        let left = slot as i32 * strip.width;
        let rect = RECT { left, right: left + strip.width, ..bounds };
        let active = strip.first + slot == ACTIVE.get();
        if active {
            theme::fill(memory, &rect, colors.background);
        }
        theme::fill(memory, &RECT { left: rect.right - 1, ..rect }, colors.line);
        let color = if active { colors.text } else { colors.bar_text };
        let name = if *modified { format!("*{name}") } else { name.clone() };
        let close = rect.right - strip.button * 3 / 4;
        text(&name, RECT { left: left + scale(ui, 10), right: close, ..rect }, color, DT_LEFT);
        text("×", RECT { left: close, ..rect }, color, DT_CENTER);
    }
    let left = strip.shown as i32 * strip.width;
    text("+", RECT { left, right: left + strip.button, ..bounds }, colors.bar_text, DT_CENTER);
    BitBlt(dc, 0, 0, right, strip.height, memory, 0, 0, SRCCOPY);
    SelectObject(memory, old_font);
    SelectObject(memory, old_bitmap);
    DeleteObject(bitmap);
    DeleteDC(memory);
}

/// Trata o mouse na barra: clique troca, "×" ou botão do meio fecha, "+" abre, roda percorre.
pub unsafe fn mouse(ui: Ui, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let mut point = POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 };
    if msg == WM_MOUSEWHEEL {
        ScreenToClient(ui.main, &mut point);
    }
    let strip = strip(ui);
    if !(0..strip.height).contains(&point.y) || point.x < 0 {
        return;
    }
    if msg == WM_MOUSEWHEEL {
        cycle(ui, ((wparam >> 16) as i16) < 0);
        return;
    }
    let slot = (point.x / strip.width) as usize;
    if slot >= strip.shown {
        if msg == WM_LBUTTONUP && point.x < strip.shown as i32 * strip.width + strip.button {
            open_blank(ui);
        }
        return;
    }
    let on_close = point.x >= (slot as i32 + 1) * strip.width - strip.button * 3 / 4;
    match msg {
        WM_LBUTTONDOWN if !on_close => activate(ui, strip.first + slot),
        WM_LBUTTONUP if on_close => close(ui, strip.first + slot),
        WM_MBUTTONUP => close(ui, strip.first + slot),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::arrange;

    #[test]
    fn strip_shrinks_then_scrolls() {
        assert_eq!(arrange(1, 0, 800, 90, 200), (0, 1, 200));
        assert_eq!(arrange(8, 7, 800, 90, 200), (0, 8, 100));
        assert_eq!(arrange(20, 0, 800, 90, 200), (0, 8, 90));
        assert_eq!(arrange(20, 19, 800, 90, 200), (12, 8, 90));
        assert_eq!(arrange(3, 2, 10, 90, 200), (2, 1, 90));
    }
}
