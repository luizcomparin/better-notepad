//! Barra de localizar e substituir, entre as abas e o editor.
//!
//! Os campos e botões são controles de verdade, para o teclado funcionar; só a aparência é nossa.

use super::editor::{self, Query};
use super::{layout, scale, send, status_font, theme, wide, Ui};
use crate::scintilla::{SCFIND_MATCHCASE, SCFIND_WHOLEWORD};
use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WHAT: u16 = 1;
const WITH: u16 = 2;
const PREVIOUS: u16 = 3;
const NEXT: u16 = 4;
const MATCH_CASE: u16 = 5;
const WHOLE_WORD: u16 = 6;
const CLOSE: u16 = 7;
const REPLACE: u16 = 8;
const REPLACE_ALL: u16 = 9;
const RESULT: u16 = 10;

/// ID, texto e largura dos botões de cada linha, da esquerda para a direita.
const FIRST_ROW: [(u16, &str, i32); 4] =
    [(PREVIOUS, "↑", 30), (NEXT, "↓", 30), (MATCH_CASE, "Aa", 34), (WHOLE_WORD, "Palavra", 62)];
const SECOND_ROW: [(u16, &str, i32); 2] = [(REPLACE, "Substituir", 78), (REPLACE_ALL, "Substituir tudo", 106)];
const ROW: i32 = 36;
/// O contador para aqui, para não pesar em arquivos enormes.
const MAX_COUNT: usize = 10_000;
// De winuser.h; o windows-sys só as tem junto com serviços do sistema.
const SS_LEFTNOWORDWRAP: u32 = 0xC;
const SS_CENTERIMAGE: u32 = 0x200;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Hidden,
    Find,
    Replace,
}

thread_local! {
    static BAR: Cell<HWND> = const { Cell::new(null_mut()) };
    static MODE: Cell<Mode> = const { Cell::new(Mode::Hidden) };
    static FLAGS: Cell<u32> = const { Cell::new(0) };
    static FONT: Cell<HFONT> = const { Cell::new(null_mut()) };
}

unsafe fn control(id: u16) -> HWND {
    GetDlgItem(BAR.get(), id as i32)
}

pub fn height(ui: Ui) -> i32 {
    match MODE.get() {
        Mode::Hidden => 0,
        Mode::Find => scale(ui, ROW),
        Mode::Replace => scale(ui, ROW * 2),
    }
}

unsafe fn create(ui: Ui) {
    let instance = GetModuleHandleW(null());
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: w!("BetterNotepadFind"),
        ..zeroed()
    };
    RegisterClassExW(&class);
    let bar = CreateWindowExW(
        WS_EX_CONTROLPARENT, class.lpszClassName, null(), WS_CHILD | WS_CLIPCHILDREN,
        0, 0, 0, 0, ui.main, null_mut(), instance, null(),
    );
    BAR.set(bar);
    let add = |class: &str, id: u16, text: &str, style: u32| unsafe {
        CreateWindowExW(
            0, wide(class).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style,
            0, 0, 0, 0, bar, id as usize as HMENU, instance, null(),
        )
    };
    let field = WS_TABSTOP | ES_AUTOHSCROLL as u32;
    let button = WS_TABSTOP | BS_OWNERDRAW as u32;
    // A ordem de criação é a da tecla Tab.
    for (id, hint) in [(WHAT, w!("Localizar")), (WITH, w!("Substituir por"))] {
        send(add("EDIT", id, "", field), EM_SETCUEBANNER, 1, hint as isize);
    }
    for (id, text, _) in FIRST_ROW.into_iter().chain(SECOND_ROW).chain([(CLOSE, "×", 0)]) {
        add("BUTTON", id, text, button);
    }
    add("STATIC", RESULT, "", SS_LEFTNOWORDWRAP | SS_CENTERIMAGE);
}

/// Abre a barra, ou só muda o foco para ela.
pub unsafe fn open(ui: Ui, replacing: bool) {
    if BAR.get().is_null() {
        create(ui);
    }
    MODE.set(if replacing { Mode::Replace } else { Mode::Find });
    let selected = editor::selected_text(ui.edit());
    if !selected.is_empty() && selected.len() < 500 && !selected.contains('\n') {
        SetWindowTextW(control(WHAT), wide(&selected).as_ptr());
    }
    show_result("");
    layout(ui);
    ShowWindow(BAR.get(), SW_SHOW);
    SetFocus(control(WHAT));
    send(control(WHAT), EM_SETSEL, 0, -1);
}

unsafe fn close(ui: Ui) {
    MODE.set(Mode::Hidden);
    // Antes de esconder: o foco não pode ficar num controle invisível.
    SetFocus(ui.edit());
    ShowWindow(BAR.get(), SW_HIDE);
    layout(ui);
}

/// Posiciona a barra e seus controles.
pub unsafe fn place(ui: Ui, left: i32, top: i32, width: i32) {
    if MODE.get() == Mode::Hidden {
        return;
    }
    let bar = BAR.get();
    let px = |value| scale(ui, value);
    MoveWindow(bar, left, top, width, height(ui), 1);
    let old = FONT.replace(status_font(ui));
    let set = |id: u16, x: i32, y: i32, w: i32, h: i32| unsafe {
        let item = control(id);
        send(item, WM_SETFONT, FONT.get() as usize, 0);
        MoveWindow(item, x, y, w.max(0), h, 1);
    };
    let buttons: i32 = FIRST_ROW.iter().map(|b| b.2 + 4).sum();
    let field = (width - px(buttons + 60)).clamp(px(80), px(300));
    for (row, id, items) in [(0, WHAT, &FIRST_ROW[..]), (1, WITH, &SECOND_ROW[..])] {
        let y = px(ROW * row);
        // A moldura do campo é pintada pela barra, em volta do controle.
        set(id, px(16), y + px(10), field - px(12), px(17));
        let mut x = px(14) + field;
        for &(id, _, w) in items {
            set(id, x, y + px(6), px(w), px(24));
            x += px(w + 4);
        }
        if row == 0 {
            set(RESULT, x + px(8), y + px(6), width - x - px(48), px(24));
        }
        ShowWindow(control(id), if row == 0 || MODE.get() == Mode::Replace { SW_SHOW } else { SW_HIDE });
    }
    for (id, _, _) in SECOND_ROW {
        ShowWindow(control(id), if MODE.get() == Mode::Replace { SW_SHOW } else { SW_HIDE });
    }
    set(CLOSE, width - px(36), px(6), px(28), px(24));
    if !old.is_null() {
        DeleteObject(old);
    }
    InvalidateRect(bar, null(), 1);
}

// ---------- Buscar ----------

unsafe fn text(id: u16) -> String {
    let mut buffer = vec![0u16; GetWindowTextLengthW(control(id)) as usize + 1];
    let len = GetWindowTextW(control(id), buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..len as usize])
}

unsafe fn show_result(text: &str) {
    SetWindowTextW(control(RESULT), wide(text).as_ptr());
    InvalidateRect(control(RESULT), null(), 1);
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    /// O texto procurado mudou: continua a partir da ocorrência atual.
    Typed,
    Next,
    Previous,
    Replace,
    ReplaceAll,
}

unsafe fn run(ui: Ui, action: Action) {
    let what = text(WHAT);
    if what.is_empty() {
        show_result("");
        return;
    }
    let with = text(WITH);
    let query = Query { what: &what, flags: FLAGS.get() };
    if action == Action::ReplaceAll {
        show_result(&match query.replace_all(ui.edit(), &with) {
            0 => "Nenhum resultado".to_owned(),
            1 => "1 substituição".to_owned(),
            count => format!("{count} substituições"),
        });
        return;
    }
    if action == Action::Replace {
        query.replace_selection(ui.edit(), &with);
    }
    let found = match action {
        Action::Typed => query.select_current(ui.edit()),
        _ => query.select_next(ui.edit(), action != Action::Previous),
    };
    if !found {
        show_result("Nenhum resultado");
        return;
    }
    let (total, current) = query.count(ui.edit(), MAX_COUNT);
    let total = if total == MAX_COUNT { format!("mais de {MAX_COUNT}") } else { total.to_string() };
    show_result(&match current {
        Some(current) => format!("{current} de {total}"),
        None => total,
    });
}

/// F3 e Shift+F3: repete a última busca, mesmo com a barra fechada.
pub unsafe fn repeat(ui: Ui, down: bool) {
    if BAR.get().is_null() || GetWindowTextLengthW(control(WHAT)) == 0 {
        open(ui, false);
        return;
    }
    run(ui, if down { Action::Next } else { Action::Previous });
}

unsafe fn toggle(ui: Ui, flag: u32) {
    FLAGS.set(FLAGS.get() ^ flag);
    InvalidateRect(BAR.get(), null(), 1);
    RedrawWindow(BAR.get(), null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
    run(ui, Action::Typed);
}

// ---------- Teclado ----------

unsafe fn inside(hwnd: HWND) -> bool {
    MODE.get() != Mode::Hidden && IsChild(BAR.get(), hwnd) != 0
}

/// Teclas próprias da barra; vem antes dos atalhos do app.
pub unsafe fn key(ui: Ui, msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    let key = msg.wParam as u16;
    if key == VK_ESCAPE && msg.hwnd == ui.edit() && editor::has_many_cursors(msg.hwnd) {
        editor::single_cursor(msg.hwnd);
        return true;
    }
    let in_bar = inside(msg.hwnd);
    if key == VK_ESCAPE && MODE.get() != Mode::Hidden && (in_bar || msg.hwnd == ui.edit()) {
        close(ui);
        return true;
    }
    if !in_bar {
        return false;
    }
    let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
    let field = GetDlgCtrlID(msg.hwnd) as u16;
    if msg.message == WM_SYSKEYDOWN {
        match key as u8 {
            b'C' => toggle(ui, SCFIND_MATCHCASE),
            b'W' => toggle(ui, SCFIND_WHOLEWORD),
            _ => return false,
        }
        return true;
    }
    match (key, field) {
        (VK_RETURN, WHAT) => run(ui, if down(VK_SHIFT) { Action::Previous } else { Action::Next }),
        (VK_RETURN, WITH) => run(ui, if down(VK_CONTROL) { Action::ReplaceAll } else { Action::Replace }),
        (VK_RETURN, _) => {
            send(msg.hwnd, BM_CLICK, 0, 0);
        }
        (VK_A, _) if down(VK_CONTROL) && !down(VK_MENU) => {
            if field == WHAT || field == WITH {
                send(msg.hwnd, EM_SETSEL, 0, -1);
            }
        }
        // Hora/Data iria parar no editor.
        (VK_F5, _) => {}
        _ => return false,
    }
    true
}

/// Tab entre os controles; vem depois dos atalhos, que incluem Ctrl+Tab.
pub unsafe fn navigate(msg: &MSG) -> bool {
    inside(msg.hwnd) && IsDialogMessageW(BAR.get(), msg) != 0
}

// ---------- Janela da barra ----------

unsafe extern "system" fn wndproc(bar: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = super::UI.get() else {
        return DefWindowProcW(bar, msg, wparam, lparam);
    };
    match msg {
        WM_COMMAND => {
            match (wparam as u16, (wparam >> 16) as u32) {
                (WHAT, EN_CHANGE) if MODE.get() != Mode::Hidden && GetFocus() == control(WHAT) => run(ui, Action::Typed),
                (PREVIOUS, BN_CLICKED) => run(ui, Action::Previous),
                (NEXT, BN_CLICKED) => run(ui, Action::Next),
                (MATCH_CASE, BN_CLICKED) => toggle(ui, SCFIND_MATCHCASE),
                (WHOLE_WORD, BN_CLICKED) => toggle(ui, SCFIND_WHOLEWORD),
                (REPLACE, BN_CLICKED) => run(ui, Action::Replace),
                (REPLACE_ALL, BN_CLICKED) => run(ui, Action::ReplaceAll),
                (CLOSE, BN_CLICKED) => close(ui),
                _ => {}
            }
            0
        }
        WM_LBUTTONDOWN => {
            SetFocus(control(WHAT));
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(ui, bar);
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let colors = theme::colors();
            let edit = msg == WM_CTLCOLOREDIT;
            let background = if edit { colors.background } else { colors.bar };
            let dc = wparam as HDC;
            SetTextColor(dc, if edit { colors.text } else { colors.bar_text });
            SetBkColor(dc, background);
            SetDCBrushColor(dc, background);
            GetStockObject(DC_BRUSH) as LRESULT
        }
        WM_DRAWITEM => {
            draw_button(&*(lparam as *const DRAWITEMSTRUCT));
            1
        }
        _ => DefWindowProcW(bar, msg, wparam, lparam),
    }
}

unsafe fn paint(ui: Ui, bar: HWND) {
    let colors = theme::colors();
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(bar, &mut paint);
    let mut client: RECT = zeroed();
    GetClientRect(bar, &mut client);
    theme::fill(dc, &client, colors.bar);
    theme::fill(dc, &RECT { top: client.bottom - 1, ..client }, colors.line);
    for id in [WHAT, WITH] {
        let mut field: RECT = zeroed();
        GetWindowRect(control(id), &mut field);
        MapWindowPoints(null_mut(), bar, (&raw mut field).cast(), 2);
        InflateRect(&mut field, scale(ui, 6), scale(ui, 4));
        theme::fill(dc, &field, colors.line);
        InflateRect(&mut field, -1, -1);
        theme::fill(dc, &field, colors.background);
    }
    EndPaint(bar, &paint);
}

unsafe fn draw_button(item: &DRAWITEMSTRUCT) {
    let colors = theme::colors();
    let on = match item.CtlID as u16 {
        MATCH_CASE => FLAGS.get() & SCFIND_MATCHCASE != 0,
        WHOLE_WORD => FLAGS.get() & SCFIND_WHOLEWORD != 0,
        _ => false,
    };
    let has = |state: u32| item.itemState & state != 0;
    let mut rect = item.rcItem;
    // Ligado ou pressionado: cores invertidas, visíveis em qualquer tema.
    let inverted = on || has(ODS_SELECTED);
    let (background, text) = if inverted { (colors.bar_text, colors.bar) } else { (colors.bar, colors.bar_text) };
    theme::fill(item.hDC, &rect, if has(ODS_FOCUS) { colors.bar_text } else { colors.line });
    InflateRect(&mut rect, -1, -1);
    theme::fill(item.hDC, &rect, background);
    let mut label = [0u16; 32];
    GetWindowTextW(item.hwndItem, label.as_mut_ptr(), 32);
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(item.hDC, text);
    DrawTextW(item.hDC, label.as_ptr(), -1, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}
