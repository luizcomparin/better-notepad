//! Interface nativa do Windows. O RichEdit usa '\r' entre linhas; o resto do app usa '\n'.

mod editor;
mod find;
mod print;
mod theme;

use crate::document::{self, Encoding, Eol, Format};
use crate::richedit::*;
use editor::Font;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use theme::Theme;

const APP_NAME: &str = "Better Notepad";
const STATUS_TIMER: usize = 1;

const NEW: u16 = 100;
const NEW_WINDOW: u16 = 101;
const OPEN: u16 = 102;
const SAVE: u16 = 103;
const SAVE_AS: u16 = 104;
const EXIT: u16 = 105;
const PAGE_SETUP: u16 = 106;
const PRINT: u16 = 107;
const UNDO: u16 = 200;
const REDO: u16 = 201;
const CUT: u16 = 202;
const COPY: u16 = 203;
const PASTE: u16 = 204;
const DELETE: u16 = 205;
const SELECT_ALL: u16 = 206;
const DATE_TIME: u16 = 207;
const FIND: u16 = 208;
const FIND_NEXT: u16 = 209;
const FIND_PREVIOUS: u16 = 210;
const REPLACE: u16 = 211;
const GO_TO: u16 = 212;
const WRAP: u16 = 300;
const CHOOSE_FONT: u16 = 301;
const ENCODING: u16 = 310; // + índice em Encoding::ALL
const EOL: u16 = 320; // + índice em Eol::ALL
const ZOOM_IN: u16 = 400;
const ZOOM_OUT: u16 = 401;
const ZOOM_RESET: u16 = 402;
const THEME: u16 = 410; // + índice em Theme::ALL

#[derive(Clone, Copy)]
struct Ui {
    main: HWND,
    edit: HWND,
    edit_menu: HMENU,
}

// Mensagens do Windows reentram no wndproc: nunca segure um borrow ao chamar a API.
thread_local! {
    static UI: Cell<Option<Ui>> = const { Cell::new(None) };
    static PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static FORMAT: Cell<Format> = Cell::new(Format::default());
    static WRAPPED: Cell<bool> = const { Cell::new(false) };
    static FONT: Cell<Font> = Cell::new(Font::default());
    static ZOOM: Cell<i32> = const { Cell::new(100) };
    static WHEEL: Cell<i32> = const { Cell::new(0) };
}

pub fn run() {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("BetterNotepad"),
            ..zeroed()
        };
        RegisterClassExW(&class);
        let (menu, edit_menu) = create_menu();
        let main = CreateWindowExW(
            0, class.lpszClassName, w!("Better Notepad"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT,
            null_mut(), menu, instance, null(),
        );
        let edit = editor::create(main, WS_CHILD | WS_VISIBLE);
        if main.is_null() || edit.is_null() {
            message(main, "Não foi possível criar a janela.", MB_ICONERROR);
            return;
        }
        let ui = Ui { main, edit, edit_menu };
        UI.set(Some(ui));
        let scale = |px: i32| px * GetDpiForWindow(main) as i32 / 96;
        SetWindowPos(main, null_mut(), 0, 0, scale(900), scale(600), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        theme::apply(ui);
        send(edit, EM_SETEVENTMASK, 0, (ENM_CHANGE | ENM_SELCHANGE) as isize);
        layout(ui);
        update_title(ui);
        update_status(ui);

        if let Some(arg) = std::env::args_os().nth(1) {
            let path = std::path::absolute(&arg).unwrap_or_else(|_| arg.into());
            if path.exists() {
                load(ui, &path);
            } else {
                // Um caminho novo só é criado ao salvar.
                PATH.set(Some(path));
                update_title(ui);
            }
        }
        ShowWindow(main, SW_SHOWDEFAULT);
        UpdateWindow(main);
        SetFocus(edit);

        let key = |modifiers, key, cmd| ACCEL { fVirt: FVIRTKEY | modifiers, key, cmd };
        let accels = [
            key(FCONTROL, b'N' as u16, NEW),
            key(FCONTROL | FSHIFT, b'N' as u16, NEW_WINDOW),
            key(FCONTROL, b'O' as u16, OPEN),
            key(FCONTROL, b'S' as u16, SAVE),
            key(FCONTROL | FSHIFT, b'S' as u16, SAVE_AS),
            key(FCONTROL, b'A' as u16, SELECT_ALL),
            key(0, VK_F5, DATE_TIME),
            key(FCONTROL, b'P' as u16, PRINT),
            key(FCONTROL, b'F' as u16, FIND),
            key(0, VK_F3, FIND_NEXT),
            key(FSHIFT, VK_F3, FIND_PREVIOUS),
            key(FCONTROL, b'H' as u16, REPLACE),
            key(FCONTROL, b'G' as u16, GO_TO),
            key(FCONTROL, VK_OEM_PLUS, ZOOM_IN),
            key(FCONTROL | FSHIFT, VK_OEM_PLUS, ZOOM_IN),
            key(FCONTROL, VK_ADD, ZOOM_IN),
            key(FCONTROL, VK_OEM_MINUS, ZOOM_OUT),
            key(FCONTROL, VK_SUBTRACT, ZOOM_OUT),
            key(FCONTROL, b'0' as u16, ZOOM_RESET),
            key(FCONTROL, VK_NUMPAD0, ZOOM_RESET),
        ];
        let table = CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if find::dialog_message(&msg) || wheel_zoom(ui, &msg) {
                continue;
            }
            if TranslateAcceleratorW(main, table, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(ui) = UI.get() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    if find::handle(ui, msg) {
        return 0;
    }
    if let Some(result) = theme::draw_menu(hwnd, msg, wparam, lparam) {
        return result;
    }
    match msg {
        WM_SIZE => layout(ui),
        WM_PAINT => paint_status(ui),
        WM_ERASEBKGND => return 1,
        WM_SETTINGCHANGE if theme::is_theme_change(lparam) => theme::apply(ui),
        WM_SYSCOLORCHANGE => theme::apply(ui),
        WM_SETFOCUS => {
            SetFocus(ui.edit);
        }
        WM_DPICHANGED => {
            let r = &*(lparam as *const RECT);
            SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_COMMAND if lparam == 0 => command(ui, wparam as u16),
        WM_COMMAND if lparam == ui.edit as isize && (wparam >> 16) as u32 == EN_CHANGE => {
            update_title(ui);
            SetTimer(hwnd, STATUS_TIMER, 30, None);
        }
        WM_NOTIFY if (*(lparam as *const NMHDR)).code == EN_SELCHANGE => {
            SetTimer(hwnd, STATUS_TIMER, 30, None);
        }
        WM_TIMER if wparam == STATUS_TIMER => {
            KillTimer(hwnd, STATUS_TIMER);
            update_status(ui);
        }
        WM_INITMENUPOPUP => update_menu(ui, wparam as HMENU),
        WM_CONTEXTMENU if wparam as HWND == ui.edit => {
            let (mut x, mut y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
            if lparam == -1 {
                let mut caret: POINT = zeroed();
                GetCaretPos(&mut caret);
                ClientToScreen(ui.edit, &mut caret);
                (x, y) = (caret.x, caret.y);
            }
            TrackPopupMenu(ui.edit_menu, TPM_RIGHTBUTTON, x, y, 0, hwnd, null());
        }
        WM_QUERYENDSESSION => return confirm_discard(ui) as LRESULT,
        WM_CLOSE => {
            if confirm_discard(ui) {
                DestroyWindow(hwnd);
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

unsafe fn command(ui: Ui, id: u16) {
    match id {
        NEW => {
            if confirm_discard(ui) {
                PATH.set(None);
                set_document(ui, "", Format::default());
            }
        }
        NEW_WINDOW => {
            let result = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
            if let Err(e) = result {
                message(ui.main, &format!("Não foi possível abrir outra janela.\n\n{e}"), MB_ICONERROR);
            }
        }
        OPEN => {
            if confirm_discard(ui) {
                if let Some(path) = file_dialog(ui, false) {
                    load(ui, &path);
                }
            }
        }
        SAVE => {
            save(ui, false);
        }
        SAVE_AS => {
            save(ui, true);
        }
        EXIT => {
            send(ui.main, WM_CLOSE, 0, 0);
        }
        UNDO => {
            send(ui.edit, EM_UNDO, 0, 0);
        }
        REDO => {
            send(ui.edit, EM_REDO, 0, 0);
        }
        CUT => {
            send(ui.edit, WM_CUT, 0, 0);
        }
        COPY => {
            send(ui.edit, WM_COPY, 0, 0);
        }
        PASTE => {
            send(ui.edit, WM_PASTE, 0, 0);
        }
        DELETE => {
            send(ui.edit, WM_CLEAR, 0, 0);
        }
        SELECT_ALL => {
            // Sem rolar até o fim, como no Bloco de Notas.
            let all = CHARRANGE { cpMin: 0, cpMax: -1 };
            send(ui.edit, EM_EXSETSEL, 0, &raw const all as isize);
        }
        DATE_TIME => {
            editor::insert(ui.edit, &date_time());
        }
        PAGE_SETUP => print::page_setup(ui),
        PRINT => print::print(ui),
        FIND => find::open(ui, false),
        FIND_NEXT => find::repeat(ui, true),
        FIND_PREVIOUS => find::repeat(ui, false),
        REPLACE => find::open(ui, true),
        GO_TO => find::go_to_line(ui, editor::caret_position(ui.edit, WRAPPED.get()).0),
        CHOOSE_FONT => choose_font(ui),
        ZOOM_IN => set_zoom(ui, ZOOM.get() + 10),
        ZOOM_OUT => set_zoom(ui, ZOOM.get() - 10),
        ZOOM_RESET => set_zoom(ui, 100),
        WRAP => {
            let wrap = !WRAPPED.get();
            WRAPPED.set(wrap);
            editor::set_wrap(ui.edit, wrap);
            update_status(ui);
        }
        _ => {
            if let Some(&theme) = id.checked_sub(THEME).and_then(|i| Theme::ALL.get(i as usize)) {
                theme::set(theme);
                theme::apply(ui);
                return;
            }
            let mut format = FORMAT.get();
            if let Some(&eol) = id.checked_sub(EOL).and_then(|i| Eol::ALL.get(i as usize)) {
                format.eol = eol;
                format.mixed_eol = false;
            } else if let Some(&encoding) = id.checked_sub(ENCODING).and_then(|i| Encoding::ALL.get(i as usize)) {
                format.encoding = encoding;
            }
            if format != FORMAT.get() {
                FORMAT.set(format);
                send(ui.edit, EM_SETMODIFY, 1, 0);
                update_title(ui);
                update_status(ui);
            }
        }
    }
}

// ---------- Arquivo ----------

unsafe fn load(ui: Ui, path: &Path) {
    match document::read_file(path) {
        Ok((text, format)) => {
            PATH.set(Some(path.to_owned()));
            set_document(ui, &text, format);
            // O RichEdit troca alguns caracteres raros (U+2028, U+2029, BEL).
            if editor::get_text(ui.edit) != text {
                let warning = "Este arquivo tem caracteres especiais que o editor não preserva. Se você salvar, eles serão alterados.";
                message(ui.main, warning, MB_ICONWARNING);
            }
        }
        Err(e) => {
            message(ui.main, &format!("Não foi possível abrir {}.\n\n{e}", path.display()), MB_ICONERROR);
        }
    }
}

unsafe fn set_document(ui: Ui, text: &str, format: Format) {
    FORMAT.set(format);
    editor::set_text(ui.edit, text);
    update_title(ui);
    update_status(ui);
}

/// Devolve `true` só se o arquivo foi gravado.
unsafe fn save(ui: Ui, ask_path: bool) -> bool {
    let current = PATH.with_borrow(Clone::clone).filter(|_| !ask_path);
    let Some(path) = current.or_else(|| file_dialog(ui, true)) else {
        return false;
    };
    let text = editor::get_text(ui.edit);
    let mut format = FORMAT.get();
    let bytes = document::encode(&text, format).or_else(|e| {
        let question = "O texto tem caracteres que não existem em ANSI.\n\nSalvar como UTF-8?";
        if message(ui.main, question, MB_ICONWARNING | MB_OKCANCEL) != IDOK {
            return Err(e);
        }
        format.encoding = Encoding::Utf8;
        document::encode(&text, format)
    });
    let Ok(bytes) = bytes else {
        return false;
    };
    if let Err(e) = document::write_file(&path, &bytes) {
        message(ui.main, &format!("Não foi possível salvar {}.\n\n{e}", path.display()), MB_ICONERROR);
        return false;
    }
    format.mixed_eol = false;
    FORMAT.set(format);
    PATH.set(Some(path));
    send(ui.edit, EM_SETMODIFY, 0, 0);
    update_title(ui);
    update_status(ui);
    true
}

/// Oferece salvar as alterações. `false` significa que a ação deve ser cancelada.
unsafe fn confirm_discard(ui: Ui) -> bool {
    if send(ui.edit, EM_GETMODIFY, 0, 0) == 0 {
        return true;
    }
    let question = format!("Deseja salvar as alterações em {}?", file_name());
    match message(ui.main, &question, MB_ICONWARNING | MB_YESNOCANCEL) {
        IDYES => save(ui, false),
        IDNO => true,
        _ => false,
    }
}

unsafe fn file_dialog(ui: Ui, saving: bool) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    if saving {
        if let Some(path) = PATH.with_borrow(Clone::clone) {
            for (slot, unit) in buffer.iter_mut().zip(path.as_os_str().encode_wide().take(32767)) {
                *slot = unit;
            }
        }
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: ui.main,
        lpstrFilter: w!("Documentos de texto (*.txt)\0*.txt\0Todos os arquivos (*.*)\0*.*\0"),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrDefExt: w!("txt"),
        Flags: OFN_EXPLORER | OFN_HIDEREADONLY | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        ..zeroed()
    };
    let accepted = if saving {
        dialog.Flags |= OFN_OVERWRITEPROMPT;
        GetSaveFileNameW(&mut dialog)
    } else {
        dialog.Flags |= OFN_FILEMUSTEXIST;
        GetOpenFileNameW(&mut dialog)
    };
    if accepted == 0 {
        return None;
    }
    let len = buffer.iter().position(|&u| u == 0)?;
    Some(OsString::from_wide(&buffer[..len]).into())
}

// ---------- Janela ----------

fn scale(ui: Ui, px: i32) -> i32 {
    px * unsafe { GetDpiForWindow(ui.main) } as i32 / 96
}

unsafe fn status_rect(ui: Ui) -> RECT {
    let mut rect: RECT = zeroed();
    GetClientRect(ui.main, &mut rect);
    rect.top = (rect.bottom - scale(ui, 24)).max(0);
    rect
}

unsafe fn layout(ui: Ui) {
    let status = status_rect(ui);
    MoveWindow(ui.edit, 0, 0, status.right, status.top, 1);
    let margin = scale(ui, 6) as isize;
    send(ui.edit, EM_SETMARGINS, (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize, margin | margin << 16);
    InvalidateRect(ui.main, &status, 0);
}

unsafe fn set_zoom(ui: Ui, percent: i32) {
    let percent = percent.clamp(10, 500);
    ZOOM.set(percent);
    send(ui.edit, EM_SETZOOM, percent as usize, 100);
    update_status(ui);
}

/// Ctrl + roda do mouse. Touchpads mandam frações de um passo (120), daí o acumulador.
unsafe fn wheel_zoom(ui: Ui, msg: &MSG) -> bool {
    if msg.message != WM_MOUSEWHEEL || msg.hwnd != ui.edit || msg.wParam & 8 == 0 {
        return false;
    }
    let total = WHEEL.get() + (msg.wParam >> 16) as i16 as i32;
    WHEEL.set(total % 120);
    if total / 120 != 0 {
        set_zoom(ui, ZOOM.get() + total / 120 * 10);
    }
    true
}

unsafe fn choose_font(ui: Ui) {
    let mut font = FONT.get();
    font.log.lfHeight = -(font.decipoints * GetDpiForSystem() as i32 / 720);
    let mut dialog: CHOOSEFONTW = zeroed();
    dialog.lStructSize = size_of::<CHOOSEFONTW>() as u32;
    dialog.hwndOwner = ui.main;
    dialog.lpLogFont = &mut font.log;
    dialog.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOVERTFONTS | CF_FORCEFONTEXIST;
    if ChooseFontW(&mut dialog) != 0 {
        font.decipoints = dialog.iPointSize;
        FONT.set(font);
        editor::set_format(ui.edit, &font, theme::colors().text);
    }
}

unsafe fn update_title(ui: Ui) {
    let mark = if send(ui.edit, EM_GETMODIFY, 0, 0) != 0 { "*" } else { "" };
    SetWindowTextW(ui.main, wide(&format!("{mark}{} - {APP_NAME}", file_name())).as_ptr());
}

unsafe fn update_status(ui: Ui) {
    InvalidateRect(ui.main, &status_rect(ui), 0);
}

unsafe fn paint_status(ui: Ui) {
    let (line, column) = editor::caret_position(ui.edit, WRAPPED.get());
    let format = FORMAT.get();
    let eol = if format.mixed_eol {
        format!("Misto, salva como {}", format.eol.label())
    } else {
        format.eol.label().to_owned()
    };
    let bar = status_rect(ui);
    // Cada parte vai até a próxima; a primeira ocupa o que sobrar.
    let parts = [
        (0, format!("Ln {line}, Col {column}")),
        (bar.right - scale(ui, 440), format!("{}%", ZOOM.get())),
        (bar.right - scale(ui, 380), eol),
        (bar.right - scale(ui, 130), format.encoding.label().to_owned()),
    ];

    let mut metrics: NONCLIENTMETRICSW = zeroed();
    metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
    let dpi = GetDpiForWindow(ui.main);
    SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&raw mut metrics).cast(), 0, dpi);
    let font = CreateFontIndirectW(&metrics.lfStatusFont);

    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(ui.main, &mut paint);
    let old = SelectObject(dc, font);
    let colors = theme::colors();
    SetTextColor(dc, colors.bar_text);
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(dc, w!("0"), 1, &mut size);
    for (i, (left, text)) in parts.iter().enumerate() {
        let left = (*left).max(if i == 0 { 0 } else { scale(ui, 120) });
        let right = parts.get(i + 1).map_or(bar.right, |next| next.0.max(scale(ui, 120)));
        let rect = RECT { left, right, ..bar };
        let text: Vec<u16> = text.encode_utf16().collect();
        let y = (bar.top + bar.bottom - size.cy) / 2;
        // Pinta fundo e texto de uma vez, sem piscar.
        SetBkColor(dc, colors.bar);
        ExtTextOutW(dc, left + scale(ui, 10), y, ETO_OPAQUE | ETO_CLIPPED, &rect, text.as_ptr(), text.len() as u32, null());
        if i > 0 {
            SetBkColor(dc, colors.line);
            ExtTextOutW(dc, 0, 0, ETO_OPAQUE, &RECT { right: left + 1, ..rect }, null(), 0, null());
        }
    }
    SelectObject(dc, old);
    EndPaint(ui.main, &paint);
    DeleteObject(font);
}

/// Devolve a barra de menus e o menu Editar, que também serve de menu de contexto.
unsafe fn create_menu() -> (HMENU, HMENU) {
    let item = |menu: HMENU, id: u16, label: &str| {
        AppendMenuW(menu, MF_STRING, id as usize, wide(label).as_ptr());
    };
    let separator = |menu: HMENU| {
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
    };
    let popup = |parent: HMENU, label: &str| {
        let menu = CreatePopupMenu();
        AppendMenuW(parent, MF_POPUP, menu as usize, wide(label).as_ptr());
        menu
    };

    let bar = CreateMenu();
    let file = popup(bar, "&Arquivo");
    item(file, NEW, "&Novo\tCtrl+N");
    item(file, NEW_WINDOW, "Nova &janela\tCtrl+Shift+N");
    item(file, OPEN, "&Abrir...\tCtrl+O");
    item(file, SAVE, "&Salvar\tCtrl+S");
    item(file, SAVE_AS, "Salvar &como...\tCtrl+Shift+S");
    separator(file);
    item(file, PAGE_SETUP, "Con&figurar página...");
    item(file, PRINT, "&Imprimir...\tCtrl+P");
    separator(file);
    item(file, EXIT, "Sai&r");

    let edit = popup(bar, "&Editar");
    item(edit, UNDO, "&Desfazer\tCtrl+Z");
    item(edit, REDO, "&Refazer\tCtrl+Y");
    separator(edit);
    item(edit, CUT, "Recor&tar\tCtrl+X");
    item(edit, COPY, "&Copiar\tCtrl+C");
    item(edit, PASTE, "C&olar\tCtrl+V");
    item(edit, DELETE, "E&xcluir\tDel");
    separator(edit);
    item(edit, FIND, "&Localizar...\tCtrl+F");
    item(edit, FIND_NEXT, "Localizar &próxima\tF3");
    item(edit, FIND_PREVIOUS, "Localizar a&nterior\tShift+F3");
    item(edit, REPLACE, "S&ubstituir...\tCtrl+H");
    item(edit, GO_TO, "&Ir para...\tCtrl+G");
    separator(edit);
    item(edit, SELECT_ALL, "&Selecionar tudo\tCtrl+A");
    item(edit, DATE_TIME, "&Hora/Data\tF5");

    let format = popup(bar, "&Formatar");
    item(format, WRAP, "&Quebra automática de linha");
    item(format, CHOOSE_FONT, "F&onte...");
    separator(format);
    let encodings = popup(format, "&Codificação ao salvar");
    for (id, encoding) in (ENCODING..).zip(Encoding::ALL) {
        item(encodings, id, encoding.label());
    }
    let eols = popup(format, "&Fim de linha ao salvar");
    for (id, eol) in (EOL..).zip(Eol::ALL) {
        item(eols, id, eol.label());
    }

    let view = popup(bar, "E&xibir");
    let zoom = popup(view, "&Zoom");
    item(zoom, ZOOM_IN, "&Ampliar\tCtrl++");
    item(zoom, ZOOM_OUT, "&Reduzir\tCtrl+-");
    item(zoom, ZOOM_RESET, "Restaurar &padrão\tCtrl+0");
    let themes = popup(view, "&Tema");
    for (id, theme) in (THEME..).zip(Theme::ALL) {
        item(themes, id, theme.label());
    }
    (bar, edit)
}

unsafe fn update_menu(ui: Ui, menu: HMENU) {
    let enable = |id: u16, on: bool| {
        EnableMenuItem(menu, id as u32, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
    };
    let check = |id: u16, on: bool| {
        CheckMenuItem(menu, id as u32, MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED });
    };
    let sel = editor::selection(ui.edit);
    for id in [CUT, COPY, DELETE] {
        enable(id, sel.cpMin != sel.cpMax);
    }
    enable(UNDO, send(ui.edit, EM_CANUNDO, 0, 0) != 0);
    enable(REDO, send(ui.edit, EM_CANREDO, 0, 0) != 0);
    enable(PASTE, send(ui.edit, EM_CANPASTE, 0, 0) != 0);
    check(WRAP, WRAPPED.get());
    for (id, theme) in (THEME..).zip(Theme::ALL) {
        check(id, theme == theme::current());
    }
    for (id, encoding) in (ENCODING..).zip(Encoding::ALL) {
        check(id, encoding == FORMAT.get().encoding);
    }
    for (id, eol) in (EOL..).zip(Eol::ALL) {
        check(id, eol == FORMAT.get().eol);
    }
}

// ---------- Utilidades ----------

unsafe fn send(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    SendMessageW(hwnd, msg, wparam, lparam)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn message(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    MessageBoxW(owner, wide(text).as_ptr(), wide(APP_NAME).as_ptr(), flags)
}

fn file_name() -> String {
    PATH.with_borrow(|path| {
        path.as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| "Sem título".to_owned(), |name| name.to_string_lossy().into_owned())
    })
}

unsafe fn date_time() -> String {
    let (mut time, mut date) = ([0u16; 80], [0u16; 80]);
    GetTimeFormatEx(null(), TIME_NOSECONDS, null(), null(), time.as_mut_ptr(), 80);
    GetDateFormatEx(null(), DATE_SHORTDATE, null(), null(), date.as_mut_ptr(), 80, null());
    let text = |buffer: &[u16]| String::from_utf16_lossy(buffer.split(|&u| u == 0).next().unwrap_or_default());
    format!("{} {}", text(&time), text(&date))
}
