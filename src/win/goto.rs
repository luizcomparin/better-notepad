//! Diálogo de ir para linha.

use super::{editor, message, send, Ui};
use crate::richedit::CHARRANGE;
use std::cell::Cell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const LINE_FIELD: i32 = 100;

thread_local! {
    /// Linha atual e total de linhas, para o diálogo.
    static LINES: Cell<(usize, usize)> = const { Cell::new((1, 1)) };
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
    let (current, total) = LINES.get();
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
