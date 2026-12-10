//! Diálogos pequenos de um campo só, montados na memória: o de ir para linha e o que pede um texto.

use super::{send, theme, wide, Ui};
use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::{EM_LIMITTEXT, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Identificador do campo nos diálogos daqui.
pub const FIELD: i32 = 100;
/// Tamanho máximo do texto pedido por `ask_text`.
const MAX_TEXT: usize = 40;

thread_local! {
    /// Texto inicial do diálogo de `ask_text` e, ao confirmar, o digitado.
    static ASK: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Pede um texto curto. `None` se o usuário cancelar.
pub unsafe fn ask_text(ui: Ui, title: &str, label: &str, initial: &str) -> Option<String> {
    ASK.set(initial.to_owned());
    let template = template(title, label, ES_AUTOHSCROLL as u32, "OK");
    let result = theme::dark_dialogs(false, || {
        DialogBoxIndirectParamW(null_mut(), template.as_ptr().cast(), ui.main, Some(ask_proc), 0)
    });
    (result == 1).then(|| ASK.with_borrow(|text| text.trim().to_owned()))
}

unsafe extern "system" fn ask_proc(dialog: HWND, msg: u32, wparam: WPARAM, _: LPARAM) -> isize {
    match (msg, wparam as u16 as i32) {
        (WM_INITDIALOG, _) => {
            let initial = ASK.with_borrow(|text| wide(text));
            SetDlgItemTextW(dialog, FIELD, initial.as_ptr());
            let field = GetDlgItem(dialog, FIELD);
            send(field, EM_LIMITTEXT, MAX_TEXT, 0);
            SetFocus(field);
            send(field, EM_SETSEL, 0, -1);
            return 0;
        }
        (WM_COMMAND, IDOK) => {
            let mut buffer = [0u16; MAX_TEXT + 1];
            let len = GetDlgItemTextW(dialog, FIELD, buffer.as_mut_ptr(), buffer.len() as i32) as usize;
            let text = String::from_utf16_lossy(&buffer[..len]);
            ASK.set(text);
            EndDialog(dialog, 1);
        }
        (WM_COMMAND, IDCANCEL) => {
            EndDialog(dialog, 0);
        }
        _ => return 0,
    }
    1
}

/// DLGTEMPLATE montado na memória, o que dispensa um arquivo de recursos: rótulo, campo
/// (com `field_style` além do básico), botão de confirmar e Cancelar.
pub fn template(title: &str, label: &str, field_style: u32, ok: &str) -> Vec<u32> {
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const LABEL: u16 = 0x82;
    let child = WS_CHILD | WS_VISIBLE;
    let items = [
        (LABEL, -1, label, child, [7, 7, 146, 9]),
        (EDIT, FIELD, "", child | WS_TABSTOP | WS_BORDER | field_style, [7, 18, 146, 13]),
        (BUTTON, IDOK, ok, child | WS_TABSTOP | BS_DEFPUSHBUTTON as u32, [49, 39, 50, 14]),
        (BUTTON, IDCANCEL, "Cancelar", child | WS_TABSTOP, [103, 39, 50, 14]),
    ];
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_MODALFRAME | DS_SETFONT) as u32;

    let mut out: Vec<u16> = Vec::new();
    let dword = |out: &mut Vec<u16>, value: u32| out.extend([value as u16, (value >> 16) as u16]);
    let text = |out: &mut Vec<u16>, value: &str| out.extend(value.encode_utf16().chain([0]));
    dword(&mut out, style);
    dword(&mut out, 0);
    out.extend([items.len() as u16, 20, 20, 160, 60, 0, 0]); // itens, x, y, largura, altura, menu, classe
    text(&mut out, title);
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
