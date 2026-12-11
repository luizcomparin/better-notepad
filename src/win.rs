//! Interface nativa do Windows: janela, mensagens, comandos e menus.

mod drop;
mod editor;
mod find;
mod goto;
mod highlight;
mod image;
mod outline;
mod pathbar;
mod picture;
mod preview;
mod print;
mod prompt;
mod session;
mod explorer;
mod sidebar;
mod tabs;
mod theme;
mod toolbar;
mod update;
mod viewer;

use crate::document::{self, Encoding, Eol};
use crate::markup::{self, Action};
use crate::scintilla::*;
use editor::Font;
use std::cell::Cell;
use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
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
use tabs::Disk;
use theme::Theme;

const APP_NAME: &str = "Better Notepad";
/// Enviada pela própria janela depois que o texto muda.
const WM_TEXT_CHANGED: u32 = WM_APP + 1; // WM_APP e 5 são de session; 2 e 3, de image; 4, de update
const STATUS_TIMER: usize = 1;
const DISK_TIMER: usize = 3; // 2 é session::AUTOSAVE_TIMER; 4, tabs::ANIMATION_TIMER; 5, preview::RENDER_TIMER;
// 6, update::UPDATE_TIMER; 7 e 8, outline::READ_TIMER e FOLLOW_TIMER

const NEW: u16 = 100;
const NEW_WINDOW: u16 = 101;
const OPEN: u16 = 102;
const SAVE: u16 = 103;
const SAVE_AS: u16 = 104;
const EXIT: u16 = 105;
const PAGE_SETUP: u16 = 106;
const PRINT: u16 = 107;
const CLOSE_TAB: u16 = 108;
const NEXT_TAB: u16 = 109;
const PREVIOUS_TAB: u16 = 110;
const REOPEN_TAB: u16 = 111;
const RELOAD: u16 = 112;
const CLEAR_RECENT: u16 = 113;
const NEW_MARKDOWN: u16 = 114;
const OPEN_FOLDER: u16 = 115;
const FAVORITE: u16 = 116;
const BROWSE_FOLDER: u16 = 117;
const RECENT: u16 = 120; // + índice em session::recent()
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
const INSERT_IMAGE: u16 = 213;
const NEXT_MATCH: u16 = 220;
const ALL_MATCHES: u16 = 221;
const DROP_CURSOR: u16 = 222;
const CURSOR_UP: u16 = 223;
const CURSOR_DOWN: u16 = 224;
const MOVE_UP: u16 = 225;
const MOVE_DOWN: u16 = 226;
const DUPLICATE_UP: u16 = 227;
const DUPLICATE_DOWN: u16 = 228;
const DELETE_LINE: u16 = 229;
const SELECT_LINE: u16 = 230;
const LINE_BELOW: u16 = 231;
const LINE_ABOVE: u16 = 232;
const WRAP: u16 = 300;
const CHOOSE_FONT: u16 = 301;
const ENCODING: u16 = 310; // + índice em Encoding::ALL
const EOL: u16 = 320; // + índice em Eol::ALL
const ZOOM_IN: u16 = 400;
const ZOOM_OUT: u16 = 401;
const ZOOM_RESET: u16 = 402;
const PREVIEW: u16 = 403;
const SIDEBAR: u16 = 404;
const LINE_NUMBERS: u16 = 405;
const OUTLINE: u16 = 406;
const THEME: u16 = 410; // + índice em Theme::ALL
// Formatação do Markdown, de MD_BOLD a MD_RULE.
const MD_BOLD: u16 = 500;
const MD_ITALIC: u16 = 501;
const MD_UNDERLINE: u16 = 502;
const MD_STRIKE: u16 = 503;
const MD_CODE: u16 = 504;
const MD_H1: u16 = 505;
const MD_H2: u16 = 506;
const MD_H3: u16 = 507;
const MD_BULLET: u16 = 508;
const MD_NUMBERED: u16 = 509;
const MD_TASK: u16 = 510;
const MD_QUOTE: u16 = 511;
const MD_LINK: u16 = 512;
const MD_IMAGE: u16 = 513;
const MD_TABLE: u16 = 514;
const MD_CODE_BLOCK: u16 = 515;
const MD_RULE: u16 = 516;
/// Ctrl+U: sublinhado no Markdown, desfazer cursor nos outros arquivos.
const CTRL_U: u16 = 520;
const WEBSITE: u16 = 600;
const ABOUT: u16 = 601;
const CHECK_UPDATES: u16 = 602;
const UPDATE_CHECK: u16 = 603;
/// Item da barra de menus que aparece quando há versão nova.
const UPDATE_NOTICE: u16 = 604;

const SITE: &str = "https://github.com/luizcomparin/better-notepad";

#[derive(Clone, Copy)]
struct Ui {
    main: HWND,
    edit_menu: HMENU,
    recent_menu: HMENU,
}

impl Ui {
    /// Editor da aba ativa.
    fn edit(self) -> HWND {
        tabs::active_edit()
    }

    /// O que a aba ativa mostra: o editor ou a visão formatada.
    unsafe fn view(self) -> HWND {
        if viewer::is_shown() {
            viewer::window()
        } else if preview::is_shown() {
            preview::window()
        } else {
            self.edit()
        }
    }
}

// Mensagens do Windows reentram no wndproc: nunca segure um borrow ao chamar a API.
thread_local! {
    static UI: Cell<Option<Ui>> = const { Cell::new(None) };
    static WRAPPED: Cell<bool> = const { Cell::new(false) };
    /// Números de linha à esquerda do texto.
    static NUMBERED: Cell<bool> = const { Cell::new(true) };
    static FONT: Cell<Font> = Cell::new(Font::default());
    static ZOOM: Cell<i32> = const { Cell::new(100) };
    static WHEEL: Cell<i32> = const { Cell::new(0) };
    /// Já há um WM_TEXT_CHANGED na fila.
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

pub fn run() {
    report_panics();
    unsafe {
        let path = std::env::args_os().nth(1).map(|arg| session::absolute(&arg));
        if path.as_ref().is_some_and(|path| session::forward(path)) {
            return;
        }
        let mut database = session::start();
        session::load_settings();
        sidebar::reload();
        // Uma segunda janela não deve cobrir exatamente a primeira.
        let saved_rect = if session::others_alive() { None } else { session::window_rect() };

        let instance = GetModuleHandleW(null());
        let class_name = wide(&session::instance_name());
        // Ícone 1 de app.rc, no tamanho exato que o Windows vai mostrar.
        let icon = |metric| {
            let size = GetSystemMetrics(metric);
            LoadImageW(instance, std::ptr::without_provenance(1), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
        };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: icon(SM_CXICON),
            hIconSm: icon(SM_CXSMICON),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&class);
        let (menu, edit_menu, recent_menu) = create_menu();
        let (x, y, width, height) = match saved_rect {
            Some((r, _)) => (r.left, r.top, r.right - r.left, r.bottom - r.top),
            None => (CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT),
        };
        let main = CreateWindowExW(
            WS_EX_ACCEPTFILES, class.lpszClassName, w!("Better Notepad"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x, y, width, height, null_mut(), menu, instance, null(),
        );
        if main.is_null() {
            message(main, "Não foi possível criar a janela.", MB_ICONERROR);
            return;
        }
        let ui = Ui { main, edit_menu, recent_menu };
        UI.set(Some(ui));
        if saved_rect.is_none() {
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(main, null_mut(), 0, 0, scale(ui, 900), scale(ui, 600), flags);
        }
        theme::apply(ui);

        let saved_tabs = session::saved_tabs().unwrap_or_else(|e| {
            // Sem conseguir ler as abas, também não podemos gravar por cima delas.
            session::stop();
            database = Err(e);
            (Vec::new(), Vec::new())
        });
        match (tabs::load_saved(saved_tabs), path) {
            (_, Some(path)) => tabs::open_path(ui, &path),
            (Some(active), None) => tabs::activate(ui, active),
            (None, None) => tabs::open_blank(ui),
        }
        let maximized = saved_rect.is_some_and(|(_, maximized)| maximized);
        ShowWindow(main, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWDEFAULT });
        UpdateWindow(main);
        SetFocus(ui.view());
        SetTimer(main, DISK_TIMER, 2000, None);
        update::start(ui);
        if let Err(e) = database {
            let text = format!("Não foi possível abrir o banco de dados. Nesta janela, abas e rascunhos não serão lembrados.\n\n{e}");
            message(main, &text, MB_ICONWARNING);
        }

        let key = |modifiers, key, cmd| ACCEL { fVirt: FVIRTKEY | modifiers, key, cmd };
        let accels = [
            key(FCONTROL, b'N' as u16, NEW),
            key(FCONTROL | FSHIFT, b'N' as u16, NEW_WINDOW),
            key(FCONTROL, b'O' as u16, OPEN),
            key(FCONTROL, b'T' as u16, NEW),
            key(FCONTROL, b'W' as u16, CLOSE_TAB),
            key(FCONTROL | FSHIFT, b'T' as u16, REOPEN_TAB),
            key(FCONTROL, VK_TAB, NEXT_TAB),
            key(FCONTROL | FSHIFT, VK_TAB, PREVIOUS_TAB),
            key(FCONTROL, b'S' as u16, SAVE),
            key(FCONTROL | FSHIFT, b'S' as u16, SAVE_AS),
            key(FCONTROL, b'A' as u16, SELECT_ALL),
            key(0, VK_F5, DATE_TIME),
            key(FCONTROL, b'P' as u16, PRINT),
            key(FCONTROL, b'D' as u16, NEXT_MATCH),
            key(FCONTROL | FSHIFT, b'L' as u16, ALL_MATCHES),
            key(FCONTROL, b'U' as u16, CTRL_U),
            key(FCONTROL, b'B' as u16, MD_BOLD),
            key(FCONTROL, b'I' as u16, MD_ITALIC),
            key(FCONTROL, b'K' as u16, MD_LINK),
            key(FCONTROL | FALT, VK_UP, CURSOR_UP),
            key(FCONTROL | FALT, VK_DOWN, CURSOR_DOWN),
            key(FALT, VK_UP, MOVE_UP),
            key(FALT, VK_DOWN, MOVE_DOWN),
            key(FALT | FSHIFT, VK_UP, DUPLICATE_UP),
            key(FALT | FSHIFT, VK_DOWN, DUPLICATE_DOWN),
            key(FCONTROL | FSHIFT, b'K' as u16, DELETE_LINE),
            key(FCONTROL, b'L' as u16, SELECT_LINE),
            key(FCONTROL, VK_RETURN, LINE_BELOW),
            key(FCONTROL | FSHIFT, VK_RETURN, LINE_ABOVE),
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
            key(FCONTROL | FSHIFT, b'V' as u16, PREVIEW),
            key(FCONTROL | FSHIFT, b'B' as u16, SIDEBAR),
            key(FCONTROL | FSHIFT, b'O' as u16, OUTLINE),
            key(FCONTROL, VK_NUMPAD0, ZOOM_RESET),
        ];
        let table = CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32);
        let mut msg: MSG = zeroed();
        let mut errors = 0u32;
        loop {
            // Só WM_QUIT (0) encerra. O -1 é um erro passageiro: com o navegador compartilhando
            // a tela, ele veio com "handle de janela inválido" e o app fechava sozinho.
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                0 => break,
                -1 => {
                    errors = errors.saturating_add(1);
                    // Se o erro se repetir sem parar, não prende o processador.
                    if errors > 100 {
                        windows_sys::Win32::System::Threading::Sleep(10);
                    }
                    continue;
                }
                _ => errors = 0,
            }
            let handled = find::key(ui, &msg)
                || tabs::wheel(ui, &msg)
                || sidebar::wheel(&msg)
                || outline::wheel(&msg)
                || wheel_zoom(ui, &msg)
                || TranslateAcceleratorW(main, table, &msg) != 0
                || find::navigate(&msg);
            if !handled {
                // A visão formatada não avisa da rolagem pelo teclado; o sumário acompanha.
                if msg.hwnd == preview::window() && matches!(msg.message, WM_KEYDOWN | WM_MOUSEWHEEL) {
                    outline::preview_scrolled(ui);
                }
                if msg.hwnd == ui.edit() {
                    if !editor::before_key(msg.hwnd, &msg) {
                        continue;
                    }
                    // Colar uma imagem e mexer nos selos (que já despacham a tecla).
                    if image::key(ui, &msg) || editor::badge_key(msg.hwnd, &msg) {
                        continue;
                    }
                }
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
    if let Some(result) = theme::draw_menu(hwnd, msg, wparam, lparam) {
        return result;
    }
    match msg {
        WM_SIZE => {
            if wparam as u32 != SIZE_MINIMIZED {
                tabs::resized(ui);
            }
            layout(ui);
        }
        WM_PAINT => paint(ui),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if !pathbar::mouse(ui, msg, lparam) && !toolbar::mouse(ui, msg, lparam) {
                tabs::mouse(ui, msg, wparam, lparam);
            }
        }
        WM_MOUSELEAVE => {
            pathbar::mouse_left(ui);
            toolbar::mouse_left(ui);
            tabs::mouse_left(ui);
        }
        WM_CAPTURECHANGED => tabs::cancel_drag(ui),
        WM_ERASEBKGND => return 1,
        WM_SETTINGCHANGE if theme::is_theme_change(lparam) => theme::apply(ui),
        WM_SYSCOLORCHANGE => theme::apply(ui),
        WM_SETFOCUS => {
            SetFocus(ui.view());
        }
        WM_DPICHANGED => {
            let r = &*(lparam as *const RECT);
            SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_COMMAND if lparam == 0 => command(ui, wparam as u16),
        WM_COMMAND if lparam as HWND == preview::window() && (wparam >> 16) as u16 == preview::EN_VSCROLL => {
            outline::preview_scrolled(ui);
        }
        WM_NOTIFY => {
            let notice = &*(lparam as *const NMHDR);
            match notice.code {
                SCN_MODIFIED => {
                    tabs::mark_dirty(notice.hwndFrom);
                    // Uma operação pode mudar o texto milhares de vezes: um aviso só, no fim.
                    if !CHANGED.replace(true) {
                        PostMessageW(hwnd, WM_TEXT_CHANGED, 0, 0);
                    }
                }
                SCN_UPDATEUI => {
                    SetTimer(hwnd, STATUS_TIMER, 30, None);
                }
                SCN_STYLENEEDED => {
                    let notice = &*(lparam as *const Notification);
                    highlight::style_needed(notice.header.hwndFrom, notice.position);
                }
                SCN_HOTSPOTRELEASECLICK => {
                    // Clique num selo de imagem. Depois, para o editor terminar o clique.
                    let notice = &*(lparam as *const Notification);
                    if notice.modifiers == 0 {
                        PostMessageW(hwnd, image::WM_SHOW_IMAGE, notice.header.hwndFrom as usize, notice.position);
                    }
                }
                SCN_DWELLSTART => {
                    let notice = &*(lparam as *const Notification);
                    viewer::hover(ui, notice.header.hwndFrom, notice.position);
                }
                SCN_DWELLEND => viewer::hide_thumbnail(),
                preview::EN_LINK => {
                    if let Some(url) = preview::clicked_link(notice.hwndFrom, lparam) {
                        open_link(ui, &url);
                    }
                }
                _ => {}
            }
        }
        WM_TEXT_CHANGED => {
            CHANGED.set(false);
            // A última linha pode ter ganhado um dígito.
            editor::set_line_numbers(ui.edit(), NUMBERED.get());
            tabs::touch(ui);
            outline::text_changed(ui);
        }
        WM_TIMER if wparam == STATUS_TIMER => {
            KillTimer(hwnd, STATUS_TIMER);
            update_status(ui);
            // O cursor ou a rolagem podem ter mudado de seção.
            outline::follow(ui);
        }
        WM_TIMER if wparam == session::AUTOSAVE_TIMER => {
            session::persist(ui);
        }
        WM_TIMER if wparam == tabs::ANIMATION_TIMER => tabs::animate(ui),
        WM_TIMER if wparam == preview::RENDER_TIMER => preview::render(ui),
        WM_TIMER if wparam == DISK_TIMER => tabs::check_disk(ui, true),
        WM_TIMER if wparam == update::UPDATE_TIMER => update::timer(ui),
        WM_TIMER if wparam == outline::READ_TIMER || wparam == outline::FOLLOW_TIMER => outline::timer(ui, wparam),
        update::WM_UPDATE_CHECKED => update::checked(ui, lparam),
        // Voltando de outro programa, que pode ter mexido no arquivo.
        WM_ACTIVATEAPP if wparam != 0 => {
            // Outra janela pode ter mudado os favoritos e as pastas fixadas.
            sidebar::reload();
            explorer::reload_roots();
            // E outro programa, os arquivos das pastas mostradas na barra lateral.
            explorer::forget_local();
            InvalidateRect(ui.main, null(), 0);
            tabs::check_disk(ui, false);
        }
        WM_ACTIVATEAPP => viewer::hide_thumbnail(),
        image::WM_SHOW_IMAGE => image::show(ui, wparam as HWND, lparam),
        image::WM_INSERT_IMAGES => {
            let dropped = Box::from_raw(lparam as *mut image::Dropped);
            if dropped.edit == ui.edit() && !preview::is_shown() {
                image::insert_files(ui, dropped.edit, Some(dropped.position), &dropped.files);
            }
        }
        WM_DROPFILES => drop::dropped_on_window(hwnd, wparam),
        WM_COPYDATA => return session::receive(ui, lparam),
        session::WM_RECEIVED => session::open_received(ui),
        // Um diálogo fechou: abre o que chegou enquanto ele estava aberto.
        WM_ENABLE if wparam != 0 => {
            PostMessageW(hwnd, session::WM_RECEIVED, 0, 0);
        }
        session::WM_OPEN_PATH => {
            let path = Box::from_raw(lparam as *mut PathBuf);
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
            tabs::open_path(ui, &path);
        }
        WM_INITMENUPOPUP => update_menu(ui, wparam as HMENU),
        WM_CONTEXTMENU if wparam as HWND == ui.view() && !viewer::is_shown() => {
            let (mut x, mut y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
            if lparam == -1 {
                let mut caret: POINT = zeroed();
                GetCaretPos(&mut caret);
                ClientToScreen(ui.view(), &mut caret);
                (x, y) = (caret.x, caret.y);
            }
            TrackPopupMenu(ui.edit_menu, TPM_RIGHTBUTTON, x, y, 0, hwnd, null());
        }
        // Ao desligar o PC, tudo volta na próxima vez, seja qual for a janela.
        WM_QUERYENDSESSION => {
            remember_settings(ui);
            return (session::persist(ui) || tabs::confirm_all(ui)) as LRESULT;
        }
        WM_CLOSE => close_window(ui),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

unsafe fn remember_settings(ui: Ui) {
    session::save_settings();
    session::save_window_rect(ui);
}

/// A última janela guarda tudo e fecha sem perguntar. As outras perguntam, porque
/// suas abas só voltariam quando o app fosse aberto do zero.
unsafe fn close_window(ui: Ui) {
    remember_settings(ui);
    if session::others_alive() || !session::persist(ui) {
        if !tabs::confirm_all(ui) {
            return;
        }
        session::forget_window();
    }
    session::stop();
    DestroyWindow(ui.main);
}

unsafe fn command(ui: Ui, id: u16) {
    // O visualizador de imagens fica por cima do editor: qualquer comando o fecha antes.
    viewer::close();
    let previewing = preview::is_shown();
    match id {
        // A visão formatada é só leitura: nada mexe no texto escondido atrás dela.
        UNDO | REDO | CUT | PASTE | DELETE | DATE_TIME | INSERT_IMAGE if previewing => {}
        // Buscar e ir para linha são do código.
        FIND | FIND_NEXT | FIND_PREVIOUS | REPLACE | GO_TO if previewing => {
            tabs::toggle_preview(ui);
            command(ui, id);
        }
        COPY if previewing => {
            send(preview::window(), WM_COPY, 0, 0);
        }
        SELECT_ALL if previewing => {
            send(preview::window(), EM_SETSEL, 0, -1);
        }
        PREVIEW => tabs::toggle_preview(ui),
        CTRL_U => command(ui, if tabs::active_is_markdown() { MD_UNDERLINE } else { DROP_CURSOR }),
        MD_BOLD..=MD_RULE if GetFocus() != ui.edit() || !tabs::active_is_markdown() => {}
        MD_BOLD..=MD_RULE => format_markdown(ui, id),
        NEW => tabs::open_blank(ui),
        NEW_MARKDOWN => tabs::open_blank_markdown(ui),
        CLOSE_TAB => tabs::close_active(ui),
        REOPEN_TAB => tabs::reopen_closed(ui),
        RELOAD => reload(ui),
        OPEN_FOLDER => pathbar::open_folder(ui),
        FAVORITE => sidebar::toggle_active(ui),
        SIDEBAR => sidebar::toggle(ui),
        OUTLINE => outline::toggle(ui),
        WEBSITE => open_link(ui, SITE),
        UPDATE_NOTICE => open_link(ui, update::PAGE),
        CHECK_UPDATES => update::check(ui, true),
        UPDATE_CHECK => update::toggle(ui),
        ABOUT => {
            let text = format!(
                "{APP_NAME} {}\n\nSubstituto leve do Bloco de Notas, com abas, rascunhos e Markdown.\n\n\
                 Código aberto, sob a licença MIT:\n{SITE}",
                env!("CARGO_PKG_VERSION")
            );
            message(ui.main, &text, MB_ICONINFORMATION);
        }
        BROWSE_FOLDER => explorer::choose(ui, None),
        CLEAR_RECENT => session::clear_recent(),
        RECENT..UNDO => open_recent(ui, (id - RECENT) as usize),
        NEXT_TAB => tabs::cycle(ui, true),
        PREVIOUS_TAB => tabs::cycle(ui, false),
        NEW_WINDOW => {
            let result = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
            if let Err(e) = result {
                message(ui.main, &format!("Não foi possível abrir outra janela.\n\n{e}"), MB_ICONERROR);
            }
        }
        OPEN => {
            if let Some(path) = file_dialog(ui, false) {
                tabs::open_path(ui, &path);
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
            send(ui.edit(), SCI_UNDO, 0, 0);
        }
        REDO => {
            send(ui.edit(), SCI_REDO, 0, 0);
        }
        // Os selos de imagem são protegidos no editor: estes comandos os tratam como blocos.
        CUT => {
            editor::around_badges(ui.edit(), true, || send(ui.edit(), SCI_CUTALLOWLINE, 0, 0));
        }
        COPY => {
            send(ui.edit(), SCI_COPYALLOWLINE, 0, 0);
        }
        PASTE => {
            if !image::paste(ui) {
                editor::around_badges(ui.edit(), false, || send(ui.edit(), SCI_PASTE, 0, 0));
            }
        }
        DELETE => {
            editor::around_badges(ui.edit(), false, || send(ui.edit(), SCI_CLEAR, 0, 0));
        }
        INSERT_IMAGE => {
            if let Some(path) = image::choose(ui) {
                image::insert_files(ui, ui.edit(), None, &[path]);
            }
        }
        SELECT_ALL => {
            send(ui.edit(), SCI_SELECTALL, 0, 0);
        }
        // Os atalhos valem na janela toda; com o foco na barra de busca, não devem mexer no texto.
        NEXT_MATCH..=LINE_ABOVE if GetFocus() != ui.edit() => {}
        NEXT_MATCH => editor::add_next_match(ui.edit()),
        ALL_MATCHES => editor::select_all_matches(ui.edit()),
        DROP_CURSOR => editor::drop_last_cursor(ui.edit()),
        CURSOR_UP => editor::add_cursor(ui.edit(), false),
        CURSOR_DOWN => editor::add_cursor(ui.edit(), true),
        MOVE_UP => editor::move_lines(ui.edit(), false),
        MOVE_DOWN => editor::move_lines(ui.edit(), true),
        DUPLICATE_UP => editor::duplicate_lines(ui.edit(), false),
        DUPLICATE_DOWN => editor::duplicate_lines(ui.edit(), true),
        DELETE_LINE => editor::delete_lines(ui.edit()),
        SELECT_LINE => editor::select_line(ui.edit()),
        LINE_BELOW => editor::insert_line(ui.edit(), true),
        LINE_ABOVE => editor::insert_line(ui.edit(), false),
        DATE_TIME => {
            editor::insert(ui.edit(), &date_time());
        }
        PAGE_SETUP => print::page_setup(ui),
        PRINT => print::print(ui),
        FIND => find::open(ui, false),
        FIND_NEXT => find::repeat(ui, true),
        FIND_PREVIOUS => find::repeat(ui, false),
        REPLACE => find::open(ui, true),
        GO_TO => goto::go_to_line(ui, editor::caret_position(ui.edit()).0),
        CHOOSE_FONT => choose_font(ui),
        ZOOM_IN => set_zoom(ui, ZOOM.get() + 10),
        ZOOM_OUT => set_zoom(ui, ZOOM.get() - 10),
        ZOOM_RESET => set_zoom(ui, 100),
        LINE_NUMBERS => {
            let on = !NUMBERED.get();
            NUMBERED.set(on);
            for edit in tabs::edits() {
                editor::set_line_numbers(edit, on);
            }
        }
        WRAP => {
            let wrap = !WRAPPED.get();
            WRAPPED.set(wrap);
            for edit in tabs::edits() {
                editor::set_wrap(edit, wrap);
            }
            update_status(ui);
        }
        _ => {
            if let Some(&theme) = id.checked_sub(THEME).and_then(|i| Theme::ALL.get(i as usize)) {
                theme::set(theme);
                theme::apply(ui);
                return;
            }
            let mut format = tabs::format();
            if let Some(&eol) = id.checked_sub(EOL).and_then(|i| Eol::ALL.get(i as usize)) {
                format.eol = eol;
                format.mixed_eol = false;
            } else if let Some(&encoding) = id.checked_sub(ENCODING).and_then(|i| Encoding::ALL.get(i as usize)) {
                format.encoding = encoding;
            }
            if format != tabs::format() {
                tabs::with(|tab| tab.format = format);
                editor::force_modified(ui.edit());
                tabs::touch(ui);
                update_status(ui);
            }
        }
    }
}

/// Escreve ou tira a sintaxe do Markdown nas linhas da seleção.
unsafe fn format_markdown(ui: Ui, id: u16) {
    let action = match id {
        MD_BOLD => Action::Bold,
        MD_ITALIC => Action::Italic,
        MD_UNDERLINE => Action::Underline,
        MD_STRIKE => Action::Strike,
        MD_CODE => Action::Code,
        MD_H1 => Action::Heading(1),
        MD_H2 => Action::Heading(2),
        MD_H3 => Action::Heading(3),
        MD_BULLET => Action::Bullet,
        MD_NUMBERED => Action::Numbered,
        MD_TASK => Action::Task,
        MD_QUOTE => Action::Quote,
        MD_LINK => Action::Link,
        MD_IMAGE => Action::Image,
        MD_TABLE => Action::Table,
        MD_CODE_BLOCK => Action::CodeBlock,
        _ => Action::Rule,
    };
    let (lines, text, selection) = editor::lines_with_selection(ui.edit());
    let edited = markup::apply(action, &text, selection.start as usize, selection.end as usize, "\r\n");
    editor::replace_lines(ui.edit(), lines, &edited.text, edited.anchor, edited.caret);
}

// ---------- Arquivo ----------

unsafe fn open_recent(ui: Ui, index: usize) {
    let Some(path) = session::recent().into_iter().nth(index) else {
        return;
    };
    if PathBuf::from(&path).exists() {
        tabs::open_path(ui, path.as_ref());
    } else {
        session::remove_recent(&path);
        message(ui.main, &format!("{path} não existe mais e saiu da lista de recentes."), MB_ICONINFORMATION);
    }
}

unsafe fn reload(ui: Ui) {
    let question = "Descartar as alterações desta aba e recarregar o arquivo do disco?";
    let modified = editor::is_modified(ui.edit());
    if modified && message(ui.main, question, MB_ICONWARNING | MB_OKCANCEL) != IDOK {
        return;
    }
    if let Err(e) = tabs::reload(ui) {
        message(ui.main, &format!("Não foi possível recarregar o arquivo.\n\n{e}"), MB_ICONERROR);
    }
}

/// Devolve `true` só se o arquivo foi gravado.
unsafe fn save(ui: Ui, ask_path: bool) -> bool {
    let (current, stamp) = tabs::with(|tab| (tab.path.clone(), tab.stamp));
    let path = match current.filter(|_| !ask_path) {
        Some(path) => {
            let on_disk = document::stamp(&path);
            let question = format!("{} foi alterado por outro programa.\n\nSubstituir pelo texto desta aba?", path.display());
            if on_disk.is_some() && on_disk != stamp && message(ui.main, &question, MB_ICONWARNING | MB_OKCANCEL) != IDOK {
                return false;
            }
            path
        }
        None => match file_dialog(ui, true) {
            Some(path) => path,
            None => return false,
        },
    };
    image::bring_along(ui, &path);
    let text = editor::get_text(ui.edit());
    let mut format = tabs::format();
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
    let stamp = document::stamp(&path);
    let saved_path = path.clone();
    tabs::with(|tab| {
        tab.format = format;
        tab.path = Some(path);
        tab.stamp = stamp;
        tab.disk = Disk::Same;
    });
    session::add_recent(&saved_path);
    editor::set_saved(ui.edit());
    tabs::touch(ui);
    update_status(ui);
    session::persist(ui);
    true
}

/// Oferece salvar as alterações. `false` significa que a ação deve ser cancelada.
unsafe fn confirm_discard(ui: Ui) -> bool {
    if !editor::is_modified(ui.edit()) {
        return true;
    }
    let question = format!("Deseja salvar as alterações em {}?", tabs::with(|tab| tab.name()));
    match message(ui.main, &question, MB_ICONWARNING | MB_YESNOCANCEL) {
        IDYES => save(ui, false),
        IDNO => true,
        _ => false,
    }
}

unsafe fn file_dialog(ui: Ui, saving: bool) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    if saving {
        let name = tabs::with(|tab| tab.path.clone().or_else(|| tab.suggested_file_name().map(Into::into)));
        if let Some(path) = name {
            for (slot, unit) in buffer.iter_mut().zip(path.as_os_str().encode_wide().take(32767)) {
                *slot = unit;
            }
        }
    }
    let filter = if saving {
        w!("Documentos de texto (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0Todos os arquivos (*.*)\0*.*\0")
    } else {
        w!("Texto e Markdown (*.txt; *.md)\0*.txt;*.md;*.markdown\0Documentos de texto (*.txt)\0*.txt\0Markdown (*.md)\0*.md;*.markdown\0Todos os arquivos (*.*)\0*.*\0")
    };
    let (markdown, extension) = tabs::with(|tab| (tab.is_markdown(), wide(tab.extension())));
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: ui.main,
        lpstrFilter: filter,
        nFilterIndex: if saving && markdown { 2 } else { 1 },
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrDefExt: extension.as_ptr(),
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

/// Link clicado na visão formatada. Endereços da web abrem no navegador; caminhos de arquivo,
/// relativos à pasta do Markdown, abrem numa aba. Nada é executado.
unsafe fn open_link(ui: Ui, url: &str) {
    let lower = url.to_ascii_lowercase();
    let web = if lower.starts_with("www.") { format!("https://{url}") } else { url.to_owned() };
    if ["http://", "https://", "mailto:"].iter().any(|scheme| web.to_ascii_lowercase().starts_with(scheme)) {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        ShellExecuteW(ui.main, w!("open"), wide(&web).as_ptr(), null(), null(), SW_SHOWNORMAL);
        return;
    }
    // Âncora dentro do próprio arquivo: não há para onde ir.
    let Some(path) = url.split('#').next().filter(|path| !path.is_empty()) else {
        return;
    };
    let path = crate::markdown::decode_url(path.strip_prefix("file:///").unwrap_or(path));
    let base = tabs::with(|tab| tab.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from));
    let full = match base {
        Some(base) => base.join(&path),
        None => PathBuf::from(&path),
    };
    if full.is_file() && crate::images::is_image(&full) {
        let title = full.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        viewer::show(ui, &full, &title);
    } else if full.is_file() {
        tabs::open_path(ui, &full);
    } else {
        message(ui.main, &format!("O link aponta para {}, que não foi encontrado.", full.display()), MB_ICONINFORMATION);
    }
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
    let bars = tabs::bottom(ui) + toolbar::height(ui);
    toolbar::place(ui);
    let side = sidebar::place(ui, bars, status.top);
    let right = status.right - outline::place(ui, side, bars, status.top);
    find::place(ui, side, bars, right - side);
    let top = bars + find::height(ui);
    MoveWindow(ui.edit(), side, top, right - side, (status.top - top).max(0), 1);
    let view = RECT { left: side, top, right, bottom: status.top.max(top) };
    preview::place(ui, view);
    viewer::place(view);
    editor::set_margin(ui.edit(), scale(ui, 6));
    InvalidateRect(ui.main, null(), 0);
}

unsafe fn set_zoom(ui: Ui, percent: i32) {
    let percent = percent.clamp(10, 500);
    ZOOM.set(percent);
    for edit in tabs::edits() {
        theme::style_text(edit);
    }
    preview::restyle(ui);
    update_status(ui);
}

/// Ctrl + roda do mouse. Touchpads mandam frações de um passo (120), daí o acumulador.
unsafe fn wheel_zoom(ui: Ui, msg: &MSG) -> bool {
    if msg.message != WM_MOUSEWHEEL || msg.hwnd != ui.view() || msg.wParam & 8 == 0 || viewer::is_shown() {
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
    dialog.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOVERTFONTS | CF_FORCEFONTEXIST | CF_ENABLEHOOK;
    dialog.lpfnHook = Some(font_preview);
    let original = FONT.get();
    if theme::dark_dialogs(false, || ChooseFontW(&mut dialog)) != 0 {
        font.decipoints = dialog.iPointSize;
        FONT.set(font);
    } else {
        FONT.set(original);
    }
    restyle_font();
}

unsafe fn restyle_font() {
    for edit in tabs::edits() {
        theme::style_text(edit);
    }
}

/// Mensagem que a prévia posta para si: na hora de CBN_SELCHANGE a caixa ainda mostra o texto antigo.
const PREVIEW_FONT: u32 = WM_APP + 1;

/// Aplica ao texto a fonte escolhida no diálogo enquanto ele está aberto; Cancelar a desfaz.
unsafe extern "system" fn font_preview(dialog: HWND, msg: u32, wparam: WPARAM, _: LPARAM) -> usize {
    const NAME: usize = 0x470;
    const STYLE: usize = 0x471;
    const SIZE: usize = 0x472;
    match msg {
        WM_COMMAND => {
            let (id, code) = (wparam & 0xFFFF, (wparam >> 16) as u32);
            let changed = matches!(code, CBN_SELCHANGE | CBN_EDITCHANGE);
            if changed && matches!(id, NAME | STYLE | SIZE) {
                PostMessageW(dialog, PREVIEW_FONT, 0, 0);
            }
        }
        PREVIEW_FONT => {
            let mut font = FONT.get();
            SendMessageW(dialog, WM_CHOOSEFONT_GETLOGFONT, 0, (&raw mut font.log) as LPARAM);
            let mut text = [0u16; 16];
            let len = GetDlgItemTextW(dialog, SIZE as i32, text.as_mut_ptr(), text.len() as i32);
            let size = String::from_utf16_lossy(&text[..len as usize]).trim().replace(',', ".");
            if let Ok(points) = size.parse::<f32>() {
                if (1.0..=1638.0).contains(&points) && font.log.lfFaceName[0] != 0 {
                    font.decipoints = (points * 10.0).round() as i32;
                    FONT.set(font);
                    restyle_font();
                }
            }
        }
        _ => {}
    }
    0
}

unsafe fn update_title(ui: Ui) {
    // Outra aba, ou um arquivo aberto: a margem precisa caber a última linha.
    editor::set_line_numbers(ui.edit(), NUMBERED.get());
    let mark = if editor::is_modified(ui.edit()) { "*" } else { "" };
    SetWindowTextW(ui.main, wide(&format!("{mark}{} - {APP_NAME}", tabs::with(|tab| tab.name()))).as_ptr());
    InvalidateRect(ui.main, null(), 0);
    // A aba ativa aparece destacada entre os favoritos.
    sidebar::refresh();
    outline::tab_changed(ui);
}

unsafe fn update_status(ui: Ui) {
    InvalidateRect(ui.main, &status_rect(ui), 0);
}

/// Fonte das barras. Quem chama apaga com DeleteObject.
unsafe fn status_font(ui: Ui) -> HFONT {
    let mut metrics: NONCLIENTMETRICSW = zeroed();
    metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
    let dpi = GetDpiForWindow(ui.main);
    SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&raw mut metrics).cast(), 0, dpi);
    CreateFontIndirectW(&metrics.lfStatusFont)
}

/// Desenha a barra de abas e a de status.
unsafe fn paint(ui: Ui) {
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(ui.main, &mut paint);
    let font = status_font(ui);
    let old = SelectObject(dc, font);
    let path = pathbar::height(ui);
    let strip = tabs::bottom(ui);
    if paint.rcPaint.top < path {
        pathbar::paint(ui, dc);
    }
    if paint.rcPaint.top < strip && paint.rcPaint.bottom > path {
        tabs::paint(ui, dc);
    }
    if paint.rcPaint.top < strip + toolbar::height(ui) && paint.rcPaint.bottom > strip {
        toolbar::paint(ui, dc);
    }
    // A animação das abas repinta só a parte de cima, sem recalcular esta.
    if paint.rcPaint.bottom > status_rect(ui).top {
        paint_status(ui, dc);
    }
    SelectObject(dc, old);
    EndPaint(ui.main, &paint);
    DeleteObject(font);
}

unsafe fn paint_status(ui: Ui, dc: HDC) {
    let (line, column) = editor::caret_position(ui.edit());
    let format = tabs::format();
    let eol = if format.mixed_eol {
        format!("Misto, salva como {}", format.eol.label())
    } else {
        format.eol.label().to_owned()
    };
    let disk = match tabs::with(|tab| tab.disk) {
        Disk::Same | Disk::Vanished => "",
        Disk::Changed => "   •   Alterado por outro programa",
        Disk::Deleted => "   •   Arquivo excluído do disco",
    };
    let bar = status_rect(ui);
    // Cada parte vai até a próxima; a primeira ocupa o que sobrar.
    let parts = [
        (0, format!("Ln {line}, Col {column}{disk}")),
        (bar.right - scale(ui, 440), format!("{}%", ZOOM.get())),
        (bar.right - scale(ui, 380), eol),
        (bar.right - scale(ui, 130), format.encoding.label().to_owned()),
    ];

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
}

/// Devolve a barra de menus, o menu Editar (que também serve de menu de contexto) e o de recentes.
unsafe fn create_menu() -> (HMENU, HMENU, HMENU) {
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
    item(file, NEW, "&Nova aba\tCtrl+N");
    item(file, NEW_MARKDOWN, "Novo arquivo .&md");
    item(file, NEW_WINDOW, "Nova &janela\tCtrl+Shift+N");
    item(file, OPEN, "&Abrir...\tCtrl+O");
    item(file, BROWSE_FOLDER, "Selecionar pas&ta ou arquivo...");
    let recent = popup(file, "Abrir r&ecente");
    item(file, RELOAD, "Recarregar do &disco");
    item(file, OPEN_FOLDER, "Abrir &pasta do arquivo");
    item(file, FAVORITE, "&Favorito");
    item(file, SAVE, "&Salvar\tCtrl+S");
    item(file, SAVE_AS, "Salvar &como...\tCtrl+Shift+S");
    separator(file);
    item(file, PAGE_SETUP, "Confi&gurar página...");
    item(file, PRINT, "&Imprimir...\tCtrl+P");
    separator(file);
    item(file, CLOSE_TAB, "&Fechar aba\tCtrl+W");
    item(file, REOPEN_TAB, "Rea&brir aba fechada\tCtrl+Shift+T");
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
    item(edit, INSERT_IMAGE, "Inserir i&magem...");

    separator(edit);
    let lines = popup(edit, "Lin&has");
    item(lines, MOVE_UP, "Mover para &cima\tAlt+↑");
    item(lines, MOVE_DOWN, "Mover para &baixo\tAlt+↓");
    item(lines, DUPLICATE_UP, "Duplicar acima\tShift+Alt+↑");
    item(lines, DUPLICATE_DOWN, "&Duplicar abaixo\tShift+Alt+↓");
    item(lines, DELETE_LINE, "&Excluir linha\tCtrl+Shift+K");
    item(lines, SELECT_LINE, "&Selecionar linha\tCtrl+L");
    item(lines, LINE_BELOW, "&Inserir linha abaixo\tCtrl+Enter");
    item(lines, LINE_ABOVE, "Inserir linha &acima\tCtrl+Shift+Enter");
    let cursors = popup(edit, "&Vários cursores");
    item(cursors, NEXT_MATCH, "Selecionar &próxima ocorrência\tCtrl+D");
    item(cursors, ALL_MATCHES, "Selecionar &todas as ocorrências\tCtrl+Shift+L");
    item(cursors, CURSOR_UP, "Cursor na linha de &cima\tCtrl+Alt+↑");
    item(cursors, CURSOR_DOWN, "Cursor na linha de &baixo\tCtrl+Alt+↓");
    item(cursors, DROP_CURSOR, "&Desfazer último cursor\tCtrl+U");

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
    separator(format);
    let markdown = popup(format, "&Markdown");
    item(markdown, MD_BOLD, "&Negrito\tCtrl+B");
    item(markdown, MD_ITALIC, "&Itálico\tCtrl+I");
    item(markdown, MD_UNDERLINE, "&Sublinhado\tCtrl+U");
    item(markdown, MD_STRIKE, "&Tachado");
    item(markdown, MD_CODE, "&Código no meio do texto");
    separator(markdown);
    item(markdown, MD_H1, "Título &1");
    item(markdown, MD_H2, "Título &2");
    item(markdown, MD_H3, "Título &3");
    separator(markdown);
    item(markdown, MD_BULLET, "&Lista");
    item(markdown, MD_NUMBERED, "Lista &numerada");
    item(markdown, MD_TASK, "Lista de t&arefas");
    item(markdown, MD_QUOTE, "Ci&tação");
    separator(markdown);
    item(markdown, MD_LINK, "Lin&k\tCtrl+K");
    item(markdown, MD_IMAGE, "I&magem");
    item(markdown, MD_TABLE, "Ta&bela");
    item(markdown, MD_CODE_BLOCK, "Bloco de &código");
    item(markdown, MD_RULE, "Linha &horizontal");

    let view = popup(bar, "E&xibir");
    let zoom = popup(view, "&Zoom");
    item(zoom, ZOOM_IN, "&Ampliar\tCtrl++");
    item(zoom, ZOOM_OUT, "&Reduzir\tCtrl+-");
    item(zoom, ZOOM_RESET, "Restaurar &padrão\tCtrl+0");
    item(view, PREVIEW, "Visão &formatada (Markdown)\tCtrl+Shift+V");
    item(view, SIDEBAR, "Barra &lateral\tCtrl+Shift+B");
    item(view, OUTLINE, "&Sumário\tCtrl+Shift+O");
    item(view, LINE_NUMBERS, "&Números de linha");
    let themes = popup(view, "&Tema");
    for (id, theme) in (THEME..).zip(Theme::ALL) {
        item(themes, id, theme.label());
    }

    let help = popup(bar, "A&juda");
    item(help, WEBSITE, "&Site do projeto");
    item(help, CHECK_UPDATES, "&Procurar atualizações agora");
    item(help, UPDATE_CHECK, "&Avisar sobre novas versões");
    separator(help);
    item(help, ABOUT, "&Sobre o Better Notepad");
    (bar, edit, recent)
}

unsafe fn fill_recent_menu(menu: HMENU) {
    while DeleteMenu(menu, 0, MF_BYPOSITION) != 0 {}
    let recent = session::recent();
    for (id, path) in (RECENT..).zip(&recent) {
        AppendMenuW(menu, MF_STRING, id as usize, wide(&path.replace('&', "&&")).as_ptr());
    }
    if recent.is_empty() {
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Nenhum arquivo"));
    } else {
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, CLEAR_RECENT as usize, w!("&Limpar lista"));
    }
}

unsafe fn update_menu(ui: Ui, menu: HMENU) {
    if menu == ui.recent_menu {
        fill_recent_menu(menu);
        return;
    }
    let enable = |id: u16, on: bool| {
        EnableMenuItem(menu, id as u32, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
    };
    let check = |id: u16, on: bool| {
        CheckMenuItem(menu, id as u32, MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED });
    };
    let writable = !preview::is_shown();
    enable(DELETE, writable && !editor::selection(ui.edit()).is_empty());
    enable(UNDO, writable && send(ui.edit(), SCI_CANUNDO, 0, 0) != 0);
    enable(REDO, writable && send(ui.edit(), SCI_CANREDO, 0, 0) != 0);
    enable(PASTE, writable && (send(ui.edit(), SCI_CANPASTE, 0, 0) != 0 || image::can_paste()));
    for id in [CUT, DATE_TIME, INSERT_IMAGE].into_iter().chain(NEXT_MATCH..=LINE_ABOVE) {
        enable(id, writable);
    }
    enable(PREVIEW, tabs::with(|tab| tab.is_markdown()));
    for id in MD_BOLD..=MD_RULE {
        enable(id, writable && tabs::active_is_markdown());
    }
    check(PREVIEW, tabs::previewing());
    enable(REOPEN_TAB, tabs::can_reopen());
    enable(RELOAD, tabs::with(|tab| tab.path.is_some()));
    enable(OPEN_FOLDER, tabs::with(|tab| tab.path.is_some()));
    let path = tabs::with(|tab| tab.path.clone());
    enable(FAVORITE, path.is_some());
    check(FAVORITE, path.as_deref().is_some_and(sidebar::is_favorite));
    check(SIDEBAR, sidebar::is_shown());
    check(OUTLINE, outline::is_shown());
    check(UPDATE_CHECK, session::update_check_enabled());
    check(WRAP, WRAPPED.get());
    check(LINE_NUMBERS, NUMBERED.get());
    for (id, theme) in (THEME..).zip(Theme::ALL) {
        check(id, theme == theme::current());
    }
    for (id, encoding) in (ENCODING..).zip(Encoding::ALL) {
        check(id, encoding == tabs::format().encoding);
    }
    for (id, eol) in (EOL..).zip(Eol::ALL) {
        check(id, eol == tabs::format().eol);
    }
}

// ---------- Utilidades ----------

unsafe fn send(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    SendMessageW(hwnd, msg, wparam, lparam)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Dica flutuante de texto variável sobre `owner`: uma só ferramenta, refeita a cada chamada com o
/// retângulo e o texto do que está sob o mouse (`None` a tira). A dica é criada na primeira vez
/// que há o que mostrar. Chame só quando o que está sob o mouse muda: refazer esconde a dica.
unsafe fn hover_tip(tip: &'static std::thread::LocalKey<Cell<HWND>>, owner: HWND, area: Option<(RECT, &str)>) {
    if tip.get().is_null() {
        if area.is_none() {
            return;
        }
        let controls = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES };
        InitCommonControlsEx(&controls);
        let style = WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX;
        let parent = GetAncestor(owner, GA_ROOT);
        let window = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, null(), style, 0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null());
        tip.set(window);
        theme::style_tooltip(window);
    }
    let mut info: TTTOOLINFOW = zeroed();
    info.cbSize = size_of::<TTTOOLINFOW>() as u32;
    info.hwnd = owner;
    SendMessageW(tip.get(), TTM_DELTOOLW, 0, (&raw const info) as LPARAM);
    if let Some((rect, text)) = area {
        let mut text = wide(text);
        info.uFlags = TTF_SUBCLASS;
        info.rect = rect;
        info.lpszText = text.as_mut_ptr();
        // A dica copia o texto.
        SendMessageW(tip.get(), TTM_ADDTOOLW, 0, (&raw const info) as LPARAM);
    }
}

/// Com `panic = "abort"`, um erro fecharia o app sem aviso. Este registra o erro em `erro.log`, na
/// pasta dos dados, e avisa antes de fechar.
fn report_panics() {
    std::panic::set_hook(Box::new(|info| {
        let mut detail = String::new();
        if let Some(dir) = session::data_dir() {
            let log = dir.join("erro.log");
            let entry = format!("{} - versão {}\n{info}\n\n", unsafe { date_time() }, env!("CARGO_PKG_VERSION"));
            let written = std::fs::create_dir_all(&dir).and_then(|()| {
                use std::io::Write;
                std::fs::OpenOptions::new().create(true).append(true).open(&log)?.write_all(entry.as_bytes())
            });
            if written.is_ok() {
                detail = format!("\n\nOs detalhes ficaram em {}.", log.display());
            }
        }
        let text = format!(
            "O {APP_NAME} encontrou um erro e vai fechar.\n\n{info}{detail}\n\n\
             O texto guardado automaticamente até agora volta na próxima abertura. \
             Se puder, conte o que aconteceu em {SITE}/issues."
        );
        unsafe { message(null_mut(), &text, MB_ICONERROR) };
    }));
}

unsafe fn message(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    theme::dark_dialogs(true, || MessageBoxW(owner, wide(text).as_ptr(), wide(APP_NAME).as_ptr(), flags))
}

unsafe fn date_time() -> String {
    let (mut time, mut date) = ([0u16; 80], [0u16; 80]);
    GetTimeFormatEx(null(), TIME_NOSECONDS, null(), null(), time.as_mut_ptr(), 80);
    GetDateFormatEx(null(), DATE_SHORTDATE, null(), null(), date.as_mut_ptr(), 80, null());
    let text = |buffer: &[u16]| String::from_utf16_lossy(buffer.split(|&u| u == 0).next().unwrap_or_default());
    format!("{} {}", text(&time), text(&date))
}
