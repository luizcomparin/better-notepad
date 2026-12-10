//! Diálogo de ir para linha.

use super::prompt::{self, FIELD as LINE_FIELD};
use super::{editor, message, send, theme, Ui};
use std::cell::Cell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// Linha atual e total de linhas, para o diálogo.
    static LINES: Cell<(usize, usize)> = const { Cell::new((1, 1)) };
}

pub unsafe fn go_to_line(ui: Ui, current: usize) {
    LINES.set((current, editor::line_count(ui.edit())));
    let template = prompt::template("Ir para linha", "Número da linha:", (ES_NUMBER | ES_AUTOHSCROLL) as u32, "Ir para");
    let line = theme::dark_dialogs(false, || {
        DialogBoxIndirectParamW(null_mut(), template.as_ptr().cast(), ui.main, Some(go_to_proc), 0)
    });
    if line > 0 {
        editor::go_to_line(ui.edit(), line as usize);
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
