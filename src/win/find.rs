//! Diálogos de localizar/substituir (os nativos do Windows) e de ir para linha.

use super::editor::{self, Query};
use super::{message, send, Ui};
use crate::richedit::CHARRANGE;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TEXT_LEN: usize = 512;
const OPTIONS: u32 = FR_DOWN | FR_MATCHCASE | FR_WHOLEWORD;

/// Última busca. O Windows escreve nela enquanto o diálogo está aberto, por isso o endereço é fixo.
struct Search {
    dialog: FINDREPLACEW,
    what: [u16; TEXT_LEN],
    with: [u16; TEXT_LEN],
}

thread_local! {
    static SEARCH: Cell<*mut Search> = const { Cell::new(null_mut()) };
    static DIALOG: Cell<HWND> = const { Cell::new(null_mut()) };
    static REPLACING: Cell<bool> = const { Cell::new(false) };
    static MESSAGE: Cell<u32> = const { Cell::new(0) };
}

/// Se a mensagem era do diálogo aberto, ele já a tratou.
pub unsafe fn dialog_message(msg: &MSG) -> bool {
    let dialog = DIALOG.get();
    !dialog.is_null() && IsDialogMessageW(dialog, msg) != 0
}

unsafe fn search() -> *mut Search {
    if SEARCH.get().is_null() {
        let search = Box::into_raw(Box::new(zeroed::<Search>()));
        (*search).dialog.Flags = FR_DOWN;
        SEARCH.set(search);
    }
    SEARCH.get()
}

fn until_nul(buffer: &[u16]) -> Vec<u16> {
    buffer.iter().copied().take_while(|&u| u != 0).collect()
}

pub unsafe fn open(ui: Ui, replacing: bool) {
    if !DIALOG.get().is_null() {
        if REPLACING.get() == replacing {
            SetFocus(DIALOG.get());
            return;
        }
        DestroyWindow(DIALOG.get());
    }
    let search = search();
    let selected: Vec<u16> = editor::selected_text(ui.edit()).encode_utf16().collect();
    if !selected.is_empty() && selected.len() < TEXT_LEN && !selected.contains(&(b'\n' as u16)) {
        (*search).what = [0; TEXT_LEN];
        (&mut (*search).what)[..selected.len()].copy_from_slice(&selected);
    }
    (*search).dialog = FINDREPLACEW {
        lStructSize: size_of::<FINDREPLACEW>() as u32,
        hwndOwner: ui.main,
        Flags: (*search).dialog.Flags & OPTIONS,
        lpstrFindWhat: (&raw mut (*search).what).cast(),
        lpstrReplaceWith: (&raw mut (*search).with).cast(),
        wFindWhatLen: (TEXT_LEN * 2) as u16,
        wReplaceWithLen: (TEXT_LEN * 2) as u16,
        ..zeroed()
    };
    MESSAGE.set(RegisterWindowMessageW(w!("commdlg_FindReplace")));
    REPLACING.set(replacing);
    let dialog = &raw mut (*search).dialog;
    DIALOG.set(if replacing { ReplaceTextW(dialog) } else { FindTextW(dialog) });
}

/// Trata os botões do diálogo. Devolve `false` se a mensagem não era dele.
pub unsafe fn handle(ui: Ui, msg: u32) -> bool {
    if MESSAGE.get() == 0 || msg != MESSAGE.get() {
        return false;
    }
    let search = search();
    let flags = (*search).dialog.Flags;
    let what = (*search).what;
    let with = until_nul(&(*search).with);
    let query = Query { what: &what, flags: flags & (FR_MATCHCASE | FR_WHOLEWORD) };
    if flags & FR_DIALOGTERM != 0 {
        DIALOG.set(null_mut());
    } else if flags & FR_REPLACEALL != 0 {
        if query.replace_all(ui.edit(), &with) == 0 {
            not_found(ui, &what);
        }
    } else if flags & (FR_REPLACE | FR_FINDNEXT) != 0 {
        if flags & FR_REPLACE != 0 {
            query.replace_selection(ui.edit(), &with);
        }
        // O diálogo de substituir não tem direção: sempre busca para baixo.
        let down = REPLACING.get() || flags & FR_DOWN != 0;
        if !query.select_next(ui.edit(), down) && flags & FR_REPLACE == 0 {
            not_found(ui, &what);
        }
    }
    true
}

/// F3 e Shift+F3: repete a última busca.
pub unsafe fn repeat(ui: Ui, down: bool) {
    let search = search();
    let what = (*search).what;
    if what[0] == 0 {
        open(ui, false);
        return;
    }
    let flags = (*search).dialog.Flags & (FR_MATCHCASE | FR_WHOLEWORD);
    if !(Query { what: &what, flags }).select_next(ui.edit(), down) {
        not_found(ui, &what);
    }
}

unsafe fn not_found(ui: Ui, what: &[u16]) {
    let owner = if DIALOG.get().is_null() { ui.main } else { DIALOG.get() };
    let text = String::from_utf16_lossy(&until_nul(what));
    message(owner, &format!("Não foi possível encontrar \"{text}\"."), MB_ICONINFORMATION);
}

// ---------- Ir para linha ----------

const LINE_FIELD: i32 = 100;

thread_local! {
    /// Linha atual e total de linhas, para o diálogo.
    static LINES: RefCell<(usize, usize)> = const { RefCell::new((1, 1)) };
}

pub unsafe fn go_to_line(ui: Ui, current: usize) {
    let starts = editor::line_starts(ui.edit());
    LINES.set((current, starts.len()));
    let template = go_to_template();
    let line = DialogBoxIndirectParamW(null_mut(), template.as_ptr().cast(), ui.main, Some(go_to_proc), 0);
    if line > 0 {
        let start = starts[line as usize - 1];
        editor::select(ui.edit(), CHARRANGE { cpMin: start, cpMax: start });
    }
}

unsafe extern "system" fn go_to_proc(dialog: HWND, msg: u32, wparam: WPARAM, _: LPARAM) -> isize {
    let (current, total) = LINES.with_borrow(|lines| *lines);
    match (msg, wparam as u16 as i32) {
        (WM_INITDIALOG, _) => {
            SetDlgItemInt(dialog, LINE_FIELD, current as u32, 0);
            return 1;
        }
        (WM_COMMAND, IDOK) => {
            let line = GetDlgItemInt(dialog, LINE_FIELD, null_mut(), 0) as usize;
            if (1..=total).contains(&line) {
                EndDialog(dialog, line as isize);
            } else {
                message(dialog, &format!("Digite um número de 1 a {total}."), MB_ICONINFORMATION);
                let field = GetDlgItem(dialog, LINE_FIELD);
                SetFocus(field);
                send(field, EM_SETSEL, 0, -1);
            }
        }
        (WM_COMMAND, IDCANCEL) => {
            EndDialog(dialog, 0);
        }
        _ => return 0,
    }
    1
}

/// DLGTEMPLATE montado na memória, o que dispensa um arquivo de recursos.
fn go_to_template() -> Vec<u32> {
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const LABEL: u16 = 0x82;
    let child = WS_CHILD | WS_VISIBLE;
    let items = [
        (LABEL, -1, "Número da linha:", child, [7, 7, 146, 9]),
        (EDIT, LINE_FIELD, "", child | WS_TABSTOP | WS_BORDER | (ES_NUMBER | ES_AUTOHSCROLL) as u32, [7, 18, 146, 13]),
        (BUTTON, IDOK, "Ir para", child | WS_TABSTOP | BS_DEFPUSHBUTTON as u32, [49, 39, 50, 14]),
        (BUTTON, IDCANCEL, "Cancelar", child | WS_TABSTOP, [103, 39, 50, 14]),
    ];
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_MODALFRAME | DS_SETFONT) as u32;

    let mut out: Vec<u16> = Vec::new();
    let dword = |out: &mut Vec<u16>, value: u32| out.extend([value as u16, (value >> 16) as u16]);
    let text = |out: &mut Vec<u16>, value: &str| out.extend(value.encode_utf16().chain([0]));
    dword(&mut out, style);
    dword(&mut out, 0);
    out.extend([items.len() as u16, 20, 20, 160, 60, 0, 0]); // itens, x, y, largura, altura, menu, classe
    text(&mut out, "Ir para linha");
    out.push(9);
    text(&mut out, "Segoe UI");
    for (class, id, label, style, rect) in items {
        out.resize(out.len().next_multiple_of(2), 0);
        dword(&mut out, style);
        dword(&mut out, 0);
        out.extend(rect);
        out.extend([id as u16, 0xFFFF, class]);
        text(&mut out, label);
        out.push(0);
    }
    out.resize(out.len().next_multiple_of(2), 0);
    out.chunks(2).map(|pair| pair[0] as u32 | (pair[1] as u32) << 16).collect()
}
