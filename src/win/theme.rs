//! Tema claro e escuro. O Windows não documenta menus e barras de rolagem escuros para
//! apps Win32; usamos as mesmas mensagens e funções internas que o Notepad++ usa.

use super::editor::{self, EditorColors};
use super::{highlight, outline, preview, sidebar, tabs, toolbar, Ui, FONT, NUMBERED, ZOOM};
use crate::markdown::Palette;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};
use std::ptr::null_mut;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "Usar o do &sistema",
            Theme::Light => "&Claro",
            Theme::Dark => "&Escuro",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Colors {
    pub background: COLORREF,
    pub text: COLORREF,
    pub bar: COLORREF,
    pub bar_text: COLORREF,
    pub line: COLORREF,
    highlight: COLORREF,
    pub disabled: COLORREF,
}

const DARK_COLORS: Colors = Colors {
    background: 0x1E1E1E,
    text: 0xE6E6E6,
    bar: 0x2B2B2B,
    bar_text: 0xE6E6E6,
    line: 0x3C3C3C,
    highlight: 0x414141,
    disabled: 0x8C8C8C,
};

thread_local! {
    static THEME: Cell<Theme> = const { Cell::new(Theme::System) };
    static DARK: Cell<bool> = const { Cell::new(false) };
}

pub fn current() -> Theme {
    THEME.get()
}

pub fn set(theme: Theme) {
    THEME.set(theme);
}

pub unsafe fn colors() -> Colors {
    if DARK.get() {
        return DARK_COLORS;
    }
    Colors {
        background: GetSysColor(COLOR_WINDOW),
        text: GetSysColor(COLOR_WINDOWTEXT),
        bar: GetSysColor(COLOR_BTNFACE),
        bar_text: GetSysColor(COLOR_BTNTEXT),
        line: GetSysColor(COLOR_3DLIGHT),
        highlight: GetSysColor(COLOR_HIGHLIGHT),
        disabled: GetSysColor(COLOR_GRAYTEXT),
    }
}

unsafe fn system_is_dark() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
        RRF_RT_REG_DWORD,
        null_mut(),
        (&raw mut light).cast(),
        &mut size,
    );
    light == 0
}

unsafe fn high_contrast() -> bool {
    let mut info: HIGHCONTRASTW = zeroed();
    info.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, (&raw mut info).cast(), 0);
    info.dwFlags & HCF_HIGHCONTRASTON != 0
}

pub unsafe fn apply(ui: Ui) {
    let dark = !high_contrast()
        && match THEME.get() {
            Theme::System => system_is_dark(),
            Theme::Light => false,
            Theme::Dark => true,
        };
    DARK.set(dark);

    if let Some(set_preferred_app_mode) = uxtheme(135) {
        const FORCE_DARK: i32 = 2;
        const FORCE_LIGHT: i32 = 3;
        let f: unsafe extern "system" fn(i32) -> i32 = transmute(set_preferred_app_mode);
        f(if dark { FORCE_DARK } else { FORCE_LIGHT });
    }
    if let Some(flush_menu_themes) = uxtheme(136) {
        flush_menu_themes();
    }
    let value = dark as i32;
    DwmSetWindowAttribute(ui.main, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const value).cast(), 4);
    for edit in tabs::edits() {
        style_editor(edit);
    }
    preview::restyle(ui);
    toolbar::restyle();
    sidebar::restyle();
    outline::restyle();
    tabs::restyle();
    RedrawWindow(ui.main, null_mut(), null_mut(), RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN);
}

/// Funções sem nome da uxtheme, localizadas pelo número.
unsafe fn uxtheme(ordinal: usize) -> FARPROC {
    GetProcAddress(GetModuleHandleW(w!("uxtheme.dll")), ordinal as *const u8)
}

/// Barras de rolagem claras ou escuras.
unsafe fn style_scrollbars(hwnd: HWND) {
    let dark = DARK.get();
    if let Some(allow_dark_mode_for_window) = uxtheme(133) {
        let f: unsafe extern "system" fn(HWND, u8) -> u8 = transmute(allow_dark_mode_for_window);
        f(hwnd, dark as u8);
    }
    SetWindowTheme(hwnd, if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, null_mut());
}

/// Aplica o tema atual a um editor: barras de rolagem, fonte e cores.
pub unsafe fn style_editor(edit: HWND) {
    style_scrollbars(edit);
    style_text(edit);
}

/// Fundo e barras da visão formatada; as cores do texto vão no RTF (`markdown_palette`).
pub unsafe fn style_preview(hwnd: HWND) {
    const EM_SETBKGNDCOLOR: u32 = WM_USER + 67;
    style_scrollbars(hwnd);
    SendMessageW(hwnd, EM_SETBKGNDCOLOR, 0, colors().background as LPARAM);
}

pub unsafe fn style_tooltip(hwnd: HWND) {
    SetWindowTheme(hwnd, if DARK.get() { w!("DarkMode_Explorer") } else { null_mut() }, null_mut());
}

/// Cores dos grupos de abas: nome, tom no tema claro e no escuro. O banco guarda o índice,
/// então cores novas só entram no fim.
pub const GROUP_COLORS: [(&str, COLORREF, COLORREF); 8] = [
    ("Cinza", 0x68635F, 0xE0DCDA),
    ("Azul", 0xE8731A, 0xF8B48A),
    ("Vermelho", 0x2530D9, 0x828BF2),
    ("Amarelo", 0x00A0E8, 0x63D6FD),
    ("Verde", 0x388018, 0x95C981),
    ("Rosa", 0x8418D0, 0xCB8BFF),
    ("Roxo", 0xF442A1, 0xFBAED7),
    ("Ciano", 0x837B00, 0xECD978),
];

/// Cor do grupo no tema atual. Um índice desconhecido (de uma versão mais nova) vira cinza.
/// Estrela dos favoritos (dourada; COLORREF é 0xBBGGRR).
pub fn star() -> COLORREF {
    if DARK.get() { 0x18C5F5 } else { 0x08A0E3 }
}

pub fn group_color(index: usize) -> COLORREF {
    let (_, light, dark) = GROUP_COLORS.get(index).copied().unwrap_or(GROUP_COLORS[0]);
    if DARK.get() { dark } else { light }
}

/// Texto legível sobre um fundo da cor dada: preto nas cores claras, branco nas escuras.
pub fn text_over(color: COLORREF) -> COLORREF {
    let (r, g, b) = (color & 0xFF, (color >> 8) & 0xFF, (color >> 16) & 0xFF);
    if r * 299 + g * 587 + b * 114 > 150_000 { 0x242120 } else { 0xFFFFFF }
}

pub unsafe fn markdown_palette() -> Palette {
    let text = colors().text;
    if DARK.get() {
        Palette { text, dim: 0xA19891, link: 0xF89344, code_back: 0x2D2D2D, border: 0x4A4A4A, background: colors().background }
    } else {
        Palette { text, dim: 0x6E6359, link: 0xDA6909, code_back: 0xFAF8F6, border: 0xDED7D0, background: colors().background }
    }
}

/// Só a parte do texto: fonte, zoom e cores.
pub unsafe fn style_text(edit: HWND) {
    let Colors { background, text, .. } = colors();
    let (selection, selection_text) =
        if DARK.get() { (0x784F26, text) } else { (GetSysColor(COLOR_HIGHLIGHT), GetSysColor(COLOR_HIGHLIGHTTEXT)) };
    let line_number = if DARK.get() { 0x858585 } else { 0x999999 };
    let colors = EditorColors { background, text, selection, selection_text, line_number };
    editor::set_style(edit, &FONT.get(), ZOOM.get(), &colors);
    // A largura da margem depende da fonte e do zoom.
    editor::set_line_numbers(edit, NUMBERED.get());
    let code_back = if DARK.get() { 0x2A2A2A } else { 0xF5F5F5 };
    highlight::define_styles(edit, DARK.get(), background, code_back);
}

// ---------- Diálogos escuros ----------
//
// Os diálogos clássicos do Windows (mensagens, fonte, configurar página e os nossos, montados em
// `prompt`) não têm tema escuro. Enquanto um deles está aberto, um gancho WH_CBT da thread pega a
// ativação de cada diálogo (#32770) e o escurece: barra de título, tema dos controles e uma
// subclasse que pinta fundo, rótulos e campos. O gancho só existe durante `dark_dialogs`, para não
// custar nada no resto do tempo. Abrir e salvar (IFileDialog) já saem escuros com o modo do app.

const DIALOG_BACK: COLORREF = 0x202020;
const DIALOG_FOOTER: COLORREF = 0x2B2B2B;
const DIALOG_FIELD: COLORREF = 0x2D2D2D;
const DIALOG_SELECTION: COLORREF = 0x784F26;
const DARKENED: windows_sys::core::PCWSTR = w!("BetterNotepadDark");

thread_local! {
    static HOOK: Cell<HHOOK> = const { Cell::new(null_mut()) };
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// O próximo diálogo ativado é uma MessageBox, que pinta a faixa dos botões por conta própria.
    static NEXT_IS_MESSAGE: Cell<bool> = const { Cell::new(false) };
}

/// Roda `open`, que abre um diálogo modal, com ele (e os que ele abrir) no tema escuro, se o
/// tema escuro estiver ativo. `message` diz se é uma MessageBox.
pub unsafe fn dark_dialogs<T>(message: bool, open: impl FnOnce() -> T) -> T {
    if !DARK.get() {
        return open();
    }
    if DEPTH.get() == 0 {
        HOOK.set(SetWindowsHookExW(WH_CBT, Some(dialog_hook), null_mut(), GetCurrentThreadId()));
    }
    DEPTH.set(DEPTH.get() + 1);
    NEXT_IS_MESSAGE.set(message);
    let result = open();
    DEPTH.set(DEPTH.get() - 1);
    if DEPTH.get() == 0 {
        UnhookWindowsHookEx(HOOK.replace(null_mut()));
    }
    result
}

unsafe fn class_of(hwnd: HWND) -> String {
    let mut name = [0u16; 32];
    let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
    String::from_utf16_lossy(&name[..len.max(0) as usize])
}

unsafe extern "system" fn dialog_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let dialog = wparam as HWND;
    if code == HCBT_ACTIVATE as i32 && GetPropW(dialog, DARKENED).is_null() && class_of(dialog) == "#32770" {
        SetPropW(dialog, DARKENED, 1 as HANDLE);
        darken_dialog(dialog, NEXT_IS_MESSAGE.replace(false));
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

unsafe fn allow_dark(hwnd: HWND) {
    if let Some(allow_dark_mode_for_window) = uxtheme(133) {
        let f: unsafe extern "system" fn(HWND, u8) -> u8 = transmute(allow_dark_mode_for_window);
        f(hwnd, 1);
    }
}

unsafe fn darken_dialog(dialog: HWND, message: bool) {
    let value = 1i32;
    DwmSetWindowAttribute(dialog, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const value).cast(), 4);
    allow_dark(dialog);
    EnumChildWindows(dialog, Some(darken_control), 0);
    SetWindowSubclass(dialog, Some(dialog_proc), 1, message as usize);
    RedrawWindow(dialog, null_mut(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
}

unsafe extern "system" fn darken_control(control: HWND, _: LPARAM) -> windows_sys::core::BOOL {
    allow_dark(control);
    match class_of(control).as_str() {
        "Button" => {
            let kind = GetWindowLongW(control, GWL_STYLE) as u32 & BS_TYPEMASK as u32;
            if kind == BS_PUSHBUTTON as u32 || kind == BS_DEFPUSHBUTTON as u32 {
                SetWindowTheme(control, w!("DarkMode_Explorer"), null_mut());
            } else {
                // Caixas de seleção, opções e molduras com tema desenham o texto escuro, ilegível;
                // sem tema, usam a cor de WM_CTLCOLORSTATIC.
                SetWindowTheme(control, w!(""), w!(""));
                if kind == BS_GROUPBOX as u32 {
                    // Sem tema, a moldura tem uma borda branca em relevo: desenhamos a nossa.
                    SetWindowSubclass(control, Some(group_box_proc), 1, 0);
                }
            }
        }
        "Edit" | "ComboBox" => {
            SetWindowTheme(control, w!("DarkMode_CFD"), null_mut());
        }
        "ListBox" | "ComboLBox" | "ScrollBar" => {
            SetWindowTheme(control, w!("DarkMode_Explorer"), null_mut());
        }
        _ => {}
    }
    1
}

/// Moldura (group box) com uma linha discreta e o título por cima dela.
unsafe extern "system" fn group_box_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut rect: RECT = zeroed();
            GetClientRect(hwnd, &mut rect);
            let old = SelectObject(dc, SendMessageW(hwnd, WM_GETFONT, 0, 0) as HGDIOBJ);
            let mut size: SIZE = zeroed();
            GetTextExtentPoint32W(dc, w!("Mg"), 2, &mut size);
            // Só as quatro linhas: os controles de dentro são irmãos da moldura, e pintar o
            // interior os apagaria.
            let top = rect.top + size.cy / 2;
            fill(dc, &RECT { bottom: top, ..rect }, DIALOG_BACK);
            for line in [
                RECT { top, bottom: top + 1, ..rect },
                RECT { top: rect.bottom - 1, ..rect },
                RECT { top, right: rect.left + 1, ..rect },
                RECT { top, left: rect.right - 1, ..rect },
            ] {
                fill(dc, &line, DARK_COLORS.line);
            }
            let mut title = [0u16; 128];
            let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            if len > 0 {
                let mut text = RECT { left: rect.left + size.cy / 2, right: rect.right, top: rect.top, bottom: rect.top + size.cy };
                SetBkColor(dc, DIALOG_BACK);
                SetBkMode(dc, OPAQUE as i32);
                SetTextColor(dc, DARK_COLORS.text);
                DrawTextW(dc, title.as_ptr(), len, &mut text, DT_SINGLELINE | DT_HIDEPREFIX);
            }
            SelectObject(dc, old);
            EndPaint(hwnd, &paint);
            0
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(group_box_proc), 1);
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_colors(dc: HDC, background: COLORREF) -> LRESULT {
    SetTextColor(dc, DARK_COLORS.text);
    SetBkColor(dc, background);
    SetDCBrushColor(dc, background);
    GetStockObject(DC_BRUSH) as LRESULT
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, message: usize,
) -> LRESULT {
    match msg {
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return paint_colors(wparam as HDC, DIALOG_BACK),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => return paint_colors(wparam as HDC, DIALOG_FIELD),
        WM_DRAWITEM => {
            let item = &*(lparam as *const DRAWITEMSTRUCT);
            if (item.CtlType == ODT_LISTBOX || item.CtlType == ODT_COMBOBOX) && draw_list_item(item) {
                return 1;
            }
        }
        WM_ERASEBKGND if message != 0 => return 1,
        WM_PAINT if message != 0 => {
            paint_message(dialog);
            return 0;
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(dialog, Some(dialog_proc), 1);
            RemovePropW(dialog, DARKENED);
        }
        _ => {}
    }
    DefSubclassProc(dialog, msg, wparam, lparam)
}

/// Fundo da MessageBox, com a faixa dos botões um pouco mais clara, como a do Windows.
unsafe fn paint_message(dialog: HWND) {
    let mut paint: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(dialog, &mut paint);
    let mut client: RECT = zeroed();
    GetClientRect(dialog, &mut client);
    fill(dc, &client, DIALOG_BACK);
    // A faixa começa acima do botão mais alto, com a mesma folga que ele tem embaixo.
    let mut top = client.bottom;
    let mut child = GetWindow(dialog, GW_CHILD);
    while !child.is_null() {
        if class_of(child) == "Button" {
            let mut rect: RECT = zeroed();
            GetWindowRect(child, &mut rect);
            MapWindowPoints(null_mut(), dialog, (&raw mut rect).cast(), 2);
            top = top.min(rect.top - (client.bottom - rect.bottom));
        }
        child = GetWindow(child, GW_HWNDNEXT);
    }
    if top < client.bottom {
        fill(dc, &RECT { top, ..client }, DIALOG_FOOTER);
    }
    EndPaint(dialog, &paint);
}

/// Item de uma lista desenhada pelo próprio diálogo (as do diálogo de fonte, que usam as cores
/// claras do sistema). Só listas que guardam o texto; as outras ficam como o diálogo desenha.
unsafe fn draw_list_item(item: &DRAWITEMSTRUCT) -> bool {
    let combo = item.CtlType == ODT_COMBOBOX;
    let style = GetWindowLongW(item.hwndItem, GWL_STYLE) as u32;
    let has_strings = if combo { style & CBS_HASSTRINGS as u32 } else { style & LBS_HASSTRINGS as u32 };
    if has_strings == 0 {
        return false;
    }
    let selected = item.itemState & ODS_SELECTED != 0;
    fill(item.hDC, &item.rcItem, if selected { DIALOG_SELECTION } else { DIALOG_FIELD });
    if item.itemID == u32::MAX {
        return true;
    }
    let (len_msg, text_msg) = if combo { (CB_GETLBTEXTLEN, CB_GETLBTEXT) } else { (LB_GETTEXTLEN, LB_GETTEXT) };
    let len = SendMessageW(item.hwndItem, len_msg, item.itemID as usize, 0);
    if len < 0 {
        return true;
    }
    let mut text = vec![0u16; len as usize + 1];
    SendMessageW(item.hwndItem, text_msg, item.itemID as usize, text.as_mut_ptr() as LPARAM);
    // A lista de fontes mostra cada nome na própria fonte, como o diálogo faz.
    let mut font = null_mut();
    const FONT_NAMES: i32 = 0x470; // cmb1 do diálogo de fonte
    if GetDlgCtrlID(item.hwndItem) == FONT_NAMES {
        let mut log: LOGFONTW = zeroed();
        let base = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HGDIOBJ;
        GetObjectW(base, size_of::<LOGFONTW>() as i32, (&raw mut log).cast());
        let face = len as usize;
        log.lfFaceName = [0; 32];
        log.lfFaceName[..face.min(31)].copy_from_slice(&text[..face.min(31)]);
        font = CreateFontIndirectW(&log);
    }
    let mut old = if font.is_null() { null_mut() } else { SelectObject(item.hDC, font) };
    // Uma fonte sem as letras do próprio nome (de símbolos, por exemplo) fica na fonte normal.
    let mut glyphs = vec![0u16; len as usize];
    let missing = |glyphs: &[u16]| glyphs.contains(&0xFFFF);
    if !font.is_null()
        && (GetGlyphIndicesW(item.hDC, text.as_ptr(), len as i32, glyphs.as_mut_ptr(), GGI_MARK_NONEXISTING_GLYPHS)
            == GDI_ERROR as u32
            || missing(&glyphs))
    {
        SelectObject(item.hDC, old);
        DeleteObject(font);
        (font, old) = (null_mut(), null_mut());
    }
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(item.hDC, DARK_COLORS.text);
    let mut rect = RECT { left: item.rcItem.left + 3, ..item.rcItem };
    DrawTextW(item.hDC, text.as_ptr(), -1, &mut rect, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    if !font.is_null() {
        SelectObject(item.hDC, old);
        DeleteObject(font);
    }
    true
}

// ---------- Barra de menus escura ----------

const WM_UAHDRAWMENU: u32 = 0x91;
const WM_UAHDRAWMENUITEM: u32 = 0x92;

#[repr(C)]
struct MenuDraw {
    menu: HMENU,
    dc: HDC,
    flags: u32,
}

#[repr(C)]
struct MenuItemDraw {
    item: DRAWITEMSTRUCT,
    draw: MenuDraw,
    position: i32,
}

pub unsafe fn fill(dc: HDC, rect: &RECT, color: COLORREF) {
    SetDCBrushColor(dc, color);
    FillRect(dc, rect, GetStockObject(DC_BRUSH));
}

/// Desenha a barra de menus no tema escuro. `None` deixa o Windows tratar a mensagem.
pub unsafe fn draw_menu(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !DARK.get() {
        return None;
    }
    match msg {
        WM_UAHDRAWMENU => {
            let draw = &*(lparam as *const MenuDraw);
            let mut info: MENUBARINFO = zeroed();
            info.cbSize = size_of::<MENUBARINFO>() as u32;
            GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut info);
            let mut window: RECT = zeroed();
            GetWindowRect(hwnd, &mut window);
            OffsetRect(&mut info.rcBar, -window.left, -window.top);
            fill(draw.dc, &info.rcBar, DARK_COLORS.bar);
            Some(1)
        }
        WM_UAHDRAWMENUITEM => {
            let MenuItemDraw { item, draw, position } = &*(lparam as *const MenuItemDraw);
            let mut label = [0u16; 64];
            GetMenuStringW(draw.menu, *position as u32, label.as_mut_ptr(), 64, MF_BYPOSITION);
            let has = |flags: u32| item.itemState & flags != 0;
            let hot = has(ODS_HOTLIGHT | ODS_SELECTED);
            fill(draw.dc, &item.rcItem, if hot { DARK_COLORS.highlight } else { DARK_COLORS.bar });
            SetBkMode(draw.dc, TRANSPARENT as i32);
            let dim = has(ODS_INACTIVE | ODS_GRAYED);
            SetTextColor(draw.dc, if dim { DARK_COLORS.disabled } else { DARK_COLORS.bar_text });
            let prefix = if has(ODS_NOACCEL) { DT_HIDEPREFIX } else { 0 };
            let mut rect = item.rcItem;
            DrawTextW(draw.dc, label.as_ptr(), -1, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | prefix);
            Some(1)
        }
        WM_NCPAINT | WM_NCACTIVATE => {
            let result = DefWindowProcW(hwnd, msg, wparam, lparam);
            // O Windows deixa uma linha clara entre o menu e o conteúdo.
            let (mut client, mut window): (RECT, RECT) = (zeroed(), zeroed());
            GetClientRect(hwnd, &mut client);
            GetWindowRect(hwnd, &mut window);
            MapWindowPoints(hwnd, null_mut(), (&raw mut client).cast(), 2);
            OffsetRect(&mut client, -window.left, -window.top);
            client.bottom = client.top;
            client.top -= 1;
            let dc = GetWindowDC(hwnd);
            fill(dc, &client, DARK_COLORS.line);
            ReleaseDC(hwnd, dc);
            Some(result)
        }
        _ => None,
    }
}

/// `true` se a mensagem WM_SETTINGCHANGE avisa de mudança no tema do sistema.
pub unsafe fn is_theme_change(lparam: LPARAM) -> bool {
    let name = lparam as *const u16;
    !name.is_null() && lstrcmp(name, "ImmersiveColorSet")
}

unsafe fn lstrcmp(name: *const u16, expected: &str) -> bool {
    expected.encode_utf16().chain([0]).enumerate().all(|(i, unit)| *name.add(i) == unit)
}

const _: () = assert!(size_of::<*mut c_void>() == 8, "os layouts de menu acima são de 64 bits");
