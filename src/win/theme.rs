//! Tema claro e escuro. O Windows não documenta menus e barras de rolagem escuros para
//! apps Win32; usamos as mesmas mensagens e funções internas que o Notepad++ usa.

use super::editor::{self, EditorColors};
use super::{highlight, preview, sidebar, tabs, toolbar, Ui, FONT, ZOOM};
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
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::*;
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
    editor::set_style(edit, &FONT.get(), ZOOM.get(), &EditorColors { background, text, selection, selection_text });
    let code_back = if DARK.get() { 0x2A2A2A } else { 0xF5F5F5 };
    highlight::define_styles(edit, DARK.get(), background, code_back);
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
