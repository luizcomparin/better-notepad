//! Operações sobre o controle RichEdit. Posições são em unidades UTF-16, com '\r' entre linhas.

use super::{send, wide};
use crate::richedit::*;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::{w, GUID};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_DELETE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CR: u16 = b'\r' as u16;
const LF: u16 = b'\n' as u16;

#[derive(Clone, Copy)]
pub struct Font {
    pub log: LOGFONTW,
    /// Tamanho em décimos de ponto.
    pub decipoints: i32,
}

impl Default for Font {
    fn default() -> Self {
        let mut log: LOGFONTW = unsafe { zeroed() };
        log.lfWeight = FW_NORMAL as i32;
        log.lfCharSet = DEFAULT_CHARSET;
        for (slot, unit) in log.lfFaceName.iter_mut().zip("Consolas".encode_utf16()) {
            *slot = unit;
        }
        Font { log, decipoints: 110 }
    }
}

pub unsafe fn create(parent: HWND, style: u32) -> HWND {
    LoadLibraryExW(w!("msftedit.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    let edit_style = ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL | ES_NOHIDESEL;
    let edit = CreateWindowExW(
        0, w!("RICHEDIT50W"), null(), style | WS_VSCROLL | WS_HSCROLL | edit_style as u32,
        0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null(),
    );
    send(edit, EM_SETTEXTMODE, (TM_PLAINTEXT | TM_MULTILEVELUNDO | TM_MULTICODEPAGE) as usize, 0);
    // O RichEdit reserva 16 bytes por passo já na criação; um valor enorme o derruba.
    send(edit, EM_SETUNDOLIMIT, 10_000, 0);
    send(edit, EM_EXLIMITTEXT, 0, 0x7FFF_FFFE);
    set_wrap(edit, false);
    edit
}

pub unsafe fn set_wrap(edit: HWND, wrap: bool) {
    send(edit, EM_SETTARGETDEVICE, 0, !wrap as isize);
}

/// Muda fonte e cor de todo o texto sem marcar o documento como modificado.
pub unsafe fn set_format(edit: HWND, font: &Font, color: COLORREF) {
    let modified = send(edit, EM_GETMODIFY, 0, 0);
    let mut format: CHARFORMATW = zeroed();
    format.cbSize = size_of::<CHARFORMATW>() as u32;
    format.dwMask = CFM_FACE | CFM_SIZE | CFM_CHARSET | CFM_COLOR | CFM_BOLD | CFM_ITALIC;
    format.yHeight = font.decipoints * 2; // twips
    format.crTextColor = color;
    format.bCharSet = font.log.lfCharSet;
    format.szFaceName = font.log.lfFaceName;
    if font.log.lfWeight >= FW_SEMIBOLD as i32 {
        format.dwEffects |= CFE_BOLD;
    }
    if font.log.lfItalic != 0 {
        format.dwEffects |= CFE_ITALIC;
    }
    send(edit, EM_SETCHARFORMAT, SCF_ALL as usize, &raw const format as isize);
    set_tab_stop(edit, 8.0 * char_width(font));
    send(edit, EM_SETMODIFY, modified as usize, 0);
}

/// Largura de um caractere, em pontos.
unsafe fn char_width(font: &Font) -> f32 {
    const EM: i32 = 1000;
    let log = LOGFONTW { lfHeight: -EM, lfWidth: 0, ..font.log };
    let dc = CreateCompatibleDC(null_mut());
    let handle = CreateFontIndirectW(&log);
    let old = SelectObject(dc, handle);
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(dc, w!("0"), 1, &mut size);
    SelectObject(dc, old);
    DeleteObject(handle);
    DeleteDC(dc);
    size.cx as f32 / EM as f32 * font.decipoints as f32 / 10.0
}

/// A tabulação padrão só é acessível pela interface COM ITextDocument (tom.h).
unsafe fn set_tab_stop(edit: HWND, points: f32) {
    const IID_ITEXTDOCUMENT: GUID = GUID::from_u128(0x8CC497C0_A1DF_11CE_8098_00AA0047BE5D);
    type QueryInterface = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type Release = unsafe extern "system" fn(*mut c_void) -> u32;
    type SetDefaultTabStop = unsafe extern "system" fn(*mut c_void, f32) -> i32;
    unsafe fn method(object: *mut c_void, index: usize) -> *const c_void {
        *(*(object as *const *const *const c_void)).add(index)
    }
    let mut ole: *mut c_void = null_mut();
    send(edit, EM_GETOLEINTERFACE, 0, &raw mut ole as isize);
    if ole.is_null() {
        return;
    }
    let mut document: *mut c_void = null_mut();
    let query: QueryInterface = std::mem::transmute(method(ole, 0));
    if query(ole, &IID_ITEXTDOCUMENT, &mut document) >= 0 {
        let set: SetDefaultTabStop = std::mem::transmute(method(document, 14));
        set(document, points);
        let release: Release = std::mem::transmute(method(document, 2));
        release(document);
    }
    let release: Release = std::mem::transmute(method(ole, 2));
    release(ole);
}

/// Insere texto puro no lugar da seleção, ou de tudo. Usa EM_STREAMIN porque
/// WM_SETTEXT e EM_REPLACESEL podem interpretar como RTF um texto iniciado por "{\rtf".
unsafe fn stream_in(edit: HWND, units: &[u16], flags: u32) {
    unsafe extern "system" fn read(cookie: usize, out: *mut u8, capacity: i32, written: *mut i32) -> u32 {
        let rest = &mut *(cookie as *mut &[u16]);
        let units = rest.len().min(capacity as usize / 2);
        std::ptr::copy_nonoverlapping(rest.as_ptr().cast(), out, units * 2);
        *written = units as i32 * 2;
        *rest = &rest[units..];
        0
    }
    let mut rest = units;
    let mut stream = EDITSTREAM { dwCookie: &raw mut rest as usize, dwError: 0, pfnCallback: Some(read) };
    send(edit, EM_STREAMIN, (SF_TEXT | SF_UNICODE | flags) as usize, &raw mut stream as isize);
}

pub unsafe fn set_text(edit: HWND, text: &str) {
    // Carregar não é editar: sem avisos de alteração.
    let events = send(edit, EM_SETEVENTMASK, 0, 0);
    let units: Vec<u16> = text.encode_utf16().map(|u| if u == LF { CR } else { u }).collect();
    stream_in(edit, &units, 0);
    send(edit, EM_EMPTYUNDOBUFFER, 0, 0);
    send(edit, EM_SETMODIFY, 0, 0);
    send(edit, EM_SETSEL, 0, 0);
    send(edit, EM_SETEVENTMASK, 0, events);
}

/// Sozinho, o RichEdit junta toda a digitação contínua num só passo de desfazer. Separa em
/// palavras e nas pausas. Chamar antes de entregar a tecla ao editor.
pub unsafe fn split_typing(edit: HWND, msg: &MSG) {
    thread_local! {
        static LAST: Cell<(bool, Option<Instant>)> = const { Cell::new((false, None)) };
    }
    const PAUSE: Duration = Duration::from_secs(1);
    let space = match msg.message {
        WM_CHAR => char::from_u32(msg.wParam as u32).is_some_and(char::is_whitespace),
        WM_KEYDOWN if msg.wParam as u16 == VK_DELETE => false,
        _ => return,
    };
    let now = Instant::now();
    let (after_space, last) = LAST.replace((space, Some(now)));
    let paused = last.is_none_or(|last| now - last > PAUSE);
    if paused || (after_space && !space) {
        send(edit, EM_STOPGROUPTYPING, 0, 0);
    }
}

/// Troca o texto mantendo cursor, rolagem e histórico de desfazer. Só o trecho diferente é
/// substituído, para recargas seguidas (um log, por exemplo) ocuparem pouca memória.
/// Devolve o tamanho do que ficou guardado no histórico.
pub unsafe fn reload_text(edit: HWND, text: &str) -> usize {
    let old = get_units(edit);
    let new: Vec<u16> = text.encode_utf16().map(|u| if u == LF { CR } else { u }).collect();
    let (start, end) = common_ends(&old, &new);
    let (removed, inserted) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if !removed.is_empty() || !inserted.is_empty() {
        let sel = selection(edit);
        let mut scroll = POINT { x: 0, y: 0 };
        send(edit, EM_GETSCROLLPOS, 0, &raw mut scroll as isize);
        send(edit, WM_SETREDRAW, 0, 0);
        send(edit, EM_STOPGROUPTYPING, 0, 0);
        let range = CHARRANGE { cpMin: start as i32, cpMax: (old.len() - end) as i32 };
        send(edit, EM_EXSETSEL, 0, &raw const range as isize);
        stream_in(edit, inserted, SFF_SELECTION);
        send(edit, EM_EXSETSEL, 0, &raw const sel as isize);
        send(edit, EM_SETSCROLLPOS, 0, &raw const scroll as isize);
        send(edit, WM_SETREDRAW, 1, 0);
        InvalidateRect(edit, null(), 1);
    }
    send(edit, EM_SETMODIFY, 0, 0);
    removed.len() + inserted.len()
}

/// Quantas unidades iguais há no começo e no fim, sem partir um par substituto (emoji).
fn common_ends(old: &[u16], new: &[u16]) -> (usize, usize) {
    let mut start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if start > 0 && (0xD800..0xDC00).contains(&old[start - 1]) {
        start -= 1;
    }
    let mut end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    if end > 0 && (0xDC00..0xE000).contains(&old[old.len() - end]) {
        end -= 1;
    }
    (start, end)
}

/// Começo do texto, suficiente/// Começo do texto, suficiente para dar nome à aba.
pub unsafe fn beginning(edit: HWND) -> String {
    to_string(get_range(edit, CHARRANGE { cpMin: 0, cpMax: length(edit).min(300) as i32 }))
}

pub unsafe fn get_text(edit: HWND) -> String {
    to_string(get_units(edit))
}

fn to_string(mut units: Vec<u16>) -> String {
    for unit in &mut units {
        if *unit == CR {
            *unit = LF;
        }
    }
    String::from_utf16_lossy(&units)
}

pub unsafe fn length(edit: HWND) -> usize {
    let request = GETTEXTLENGTHEX { flags: GTL_NUMCHARS | GTL_PRECISE, codepage: 1200 };
    send(edit, EM_GETTEXTLENGTHEX, &raw const request as usize, 0).max(0) as usize
}

unsafe fn get_units(edit: HWND) -> Vec<u16> {
    let mut buffer = vec![0u16; length(edit) + 1];
    let mut request: GETTEXTEX = zeroed();
    request.cb = (buffer.len() * 2) as u32;
    request.codepage = 1200;
    let copied = send(edit, EM_GETTEXTEX, &raw const request as usize, buffer.as_mut_ptr() as isize);
    buffer.truncate(copied.max(0) as usize);
    buffer
}

unsafe fn get_range(edit: HWND, range: CHARRANGE) -> Vec<u16> {
    let mut buffer = vec![0u16; (range.cpMax - range.cpMin).max(0) as usize + 1];
    if range.cpMax > range.cpMin {
        let mut request: TEXTRANGEW = zeroed();
        request.chrg = range;
        request.lpstrText = buffer.as_mut_ptr();
        let copied = send(edit, EM_GETTEXTRANGE, 0, &raw mut request as isize);
        buffer.truncate(copied.max(0) as usize);
    } else {
        buffer.clear();
    }
    buffer
}

pub unsafe fn selection(edit: HWND) -> CHARRANGE {
    let mut sel = CHARRANGE { cpMin: 0, cpMax: 0 };
    send(edit, EM_EXGETSEL, 0, &raw mut sel as isize);
    sel
}

pub unsafe fn select(edit: HWND, range: CHARRANGE) {
    send(edit, EM_EXSETSEL, 0, &raw const range as isize);
    send(edit, EM_SCROLLCARET, 0, 0);
}

pub unsafe fn selected_text(edit: HWND) -> String {
    to_string(get_range(edit, selection(edit)))
}

/// Linha e coluna do cursor, contando linhas do arquivo e não as da quebra automática.
pub unsafe fn caret_position(edit: HWND, wrapped: bool) -> (usize, usize) {
    let caret = selection(edit).cpMin;
    if !wrapped {
        let line = send(edit, EM_EXLINEFROMCHAR, 0, caret as isize);
        let start = send(edit, EM_LINEINDEX, line as usize, 0);
        return (line as usize + 1, (caret as isize - start) as usize + 1);
    }
    let before = get_range(edit, CHARRANGE { cpMin: 0, cpMax: caret });
    let line = before.iter().filter(|&&u| u == CR).count();
    let start = before.iter().rposition(|&u| u == CR).map_or(0, |i| i + 1);
    (line + 1, before.len() - start + 1)
}

/// Posição em que começa cada linha do arquivo.
pub unsafe fn line_starts(edit: HWND) -> Vec<i32> {
    let units = get_units(edit);
    let breaks = units.iter().enumerate().filter(|(_, &u)| u == CR);
    std::iter::once(0).chain(breaks.map(|(i, _)| i as i32 + 1)).collect()
}

// ---------- Localizar e substituir ----------

#[derive(Clone, Copy)]
pub struct Query<'a> {
    /// Terminado em zero.
    pub what: &'a [u16],
    /// FR_MATCHCASE e FR_WHOLEWORD.
    pub flags: u32,
}

impl Query<'_> {
    /// Busca para trás quando `from > to`; `to == -1` é o fim do texto.
    unsafe fn find(self, edit: HWND, from: i32, to: i32) -> Option<CHARRANGE> {
        let mut request = FINDTEXTEXW {
            chrg: CHARRANGE { cpMin: from, cpMax: to },
            lpstrText: self.what.as_ptr(),
            chrgText: CHARRANGE { cpMin: -1, cpMax: -1 },
        };
        let down = if to == -1 || to >= from { FR_DOWN } else { 0 };
        let found = send(edit, EM_FINDTEXTEXW, (self.flags | down) as usize, &raw mut request as isize);
        let range = request.chrgText;
        (found >= 0 && range.cpMax > range.cpMin).then_some(range)
    }

    /// Seleciona a próxima ocorrência, dando a volta no documento.
    pub unsafe fn select_next(self, edit: HWND, down: bool) -> bool {
        let sel = selection(edit);
        let found = if down {
            self.find(edit, sel.cpMax, -1).or_else(|| self.find(edit, 0, -1))
        } else {
            let before = if sel.cpMin > 0 { self.find(edit, sel.cpMin, 0) } else { None };
            before.or_else(|| self.find(edit, length(edit) as i32, 0))
        };
        if let Some(range) = found {
            select(edit, range);
        }
        found.is_some()
    }

    /// Seleciona a ocorrência a partir do início da seleção, para a busca durante a digitação.
    pub unsafe fn select_current(self, edit: HWND) -> bool {
        let start = selection(edit).cpMin;
        let found = self.find(edit, start, -1).or_else(|| self.find(edit, 0, -1));
        if let Some(range) = found {
            select(edit, range);
        }
        found.is_some()
    }

    /// Troca a seleção, se ela for uma ocorrência.
    pub unsafe fn replace_selection(self, edit: HWND, with: &[u16]) {
        let sel = selection(edit);
        if sel.cpMax > sel.cpMin && self.find(edit, sel.cpMin, -1) == Some(sel) {
            stream_in(edit, with, SFF_SELECTION);
        }
    }

    /// Troca tudo numa única operação, para que um só Ctrl+Z desfaça.
    pub unsafe fn replace_all(self, edit: HWND, with: &[u16]) -> usize {
        let units = get_units(edit);
        let mut matches: Vec<CHARRANGE> = Vec::new();
        while let Some(range) = self.find(edit, matches.last().map_or(0, |m| m.cpMax), -1) {
            matches.push(range);
        }
        let (Some(first), Some(last)) = (matches.first(), matches.last()) else {
            return 0;
        };
        let mut replaced = Vec::new();
        let mut position = first.cpMin;
        for range in &matches {
            replaced.extend_from_slice(&units[position as usize..range.cpMin as usize]);
            replaced.extend_from_slice(with);
            position = range.cpMax;
        }
        let caret = selection(edit).cpMin;
        select(edit, CHARRANGE { cpMin: first.cpMin, cpMax: last.cpMax });
        stream_in(edit, &replaced, SFF_SELECTION);
        select(edit, CHARRANGE { cpMin: caret, cpMax: caret });
        matches.len()
    }
}

/// Insere texto na posição do cursor, com desfazer.
pub unsafe fn insert(edit: HWND, text: &str) {
    send(edit, EM_REPLACESEL, 1, wide(text).as_ptr() as isize);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Editor invisível, destruído junto com a thread do teste.
    unsafe fn editor(text: &str) -> HWND {
        let edit = create(null_mut(), WS_POPUP);
        assert!(!edit.is_null());
        set_format(edit, &Font::default(), 0);
        set_text(edit, text);
        edit
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// O que entra no RichEdit tem de sair idêntico.
    #[test]
    fn preserves_text() {
        unsafe {
            let edit = editor("");
            let big = "linha com acentuação e 😀\n".repeat(50_000);
            let cases = [
                "",
                "\n",
                "a",
                "a\n",
                "a\n\n\nb\n",
                "\tação €\t",
                "{\\rtf1 {\\b negrito}}",
                "日本語 עברית",
                "a\u{b}b\u{c}c",
                "a\u{85}b",
                "\u{feff}a",
                "a\u{a0}\u{ad}\u{200d}b",
                "a\u{1}\u{1a}\u{1b}b",
                &big,
            ];
            let mut failures = Vec::new();
            for text in cases {
                set_text(edit, text);
                let got = get_text(edit);
                if got != text {
                    let start = |s: &str| s.chars().take(40).collect::<String>();
                    failures.push(format!("{:?} virou {:?}", start(text), start(&got)));
                }
                assert_eq!(send(edit, EM_GETMODIFY, 0, 0), 0);
            }
            assert!(failures.is_empty(), "{failures:#?}");
        }
    }

    #[test]
    fn caret_position_and_line_starts() {
        unsafe {
            let edit = editor("um\ndois\ntrês");
            assert_eq!(line_starts(edit), [0, 3, 8]);
            for wrapped in [false, true] {
                set_wrap(edit, wrapped);
                send(edit, EM_SETSEL, 0, 0);
                assert_eq!(caret_position(edit, wrapped), (1, 1));
                send(edit, EM_SETSEL, 5, 5);
                assert_eq!(caret_position(edit, wrapped), (2, 3));
            }
        }
    }

    #[test]
    fn format_change_keeps_undo_and_modified_state() {
        unsafe {
            let edit = editor("abc");
            set_format(edit, &Font::default(), 0xFFFFFF);
            assert_eq!(send(edit, EM_GETMODIFY, 0, 0), 0);
            assert_eq!(send(edit, EM_CANUNDO, 0, 0), 0, "mudar a cor entrou no desfazer");
            insert(edit, "x");
            set_format(edit, &Font::default(), 0);
            assert_ne!(send(edit, EM_GETMODIFY, 0, 0), 0);
            send(edit, EM_UNDO, 0, 0);
            assert_eq!(get_text(edit), "abc");
        }
    }

    #[test]
    fn find_wraps_in_both_directions() {
        unsafe {
            let edit = editor("Ação acao\nação");
            let what = units("ação\0");
            let query = Query { what: &what, flags: 0 };
            let mut visited = Vec::new();
            for down in [true, true, true, false, false, false] {
                assert!(query.select_next(edit, down));
                visited.push(selection(edit).cpMin);
            }
            assert_eq!(visited, [0, 10, 0, 10, 0, 10]);

            send(edit, EM_SETSEL, 0, 0);
            assert!(Query { what: &what, flags: FR_MATCHCASE }.select_next(edit, true));
            assert_eq!(selection(edit).cpMin, 10);
            assert!(!Query { what: &units("aç\0"), flags: FR_WHOLEWORD }.select_next(edit, true));
        }
    }

    #[test]
    fn replace_all_is_one_undo_step() {
        unsafe {
            let original = "{\\rtf1 a}\na\u{b}b A\n\na\n";
            for (with, expected) in [
                ("aa", "{\\rtf1 aa}\naa\u{b}b aa\n\naa\n"),
                ("", "{\\rtf1 }\n\u{b}b \n\n\n"),
            ] {
                let edit = editor(original);
                assert_eq!(Query { what: &units("a\0"), flags: 0 }.replace_all(edit, &units(with)), 4);
                assert_eq!(get_text(edit), expected);
                assert_ne!(send(edit, EM_GETMODIFY, 0, 0), 0);
                send(edit, EM_UNDO, 0, 0);
                assert_eq!(get_text(edit), original);
            }
            let edit = editor("{x} {x}\n");
            let what = units("{\0");
            assert_eq!(Query { what: &what, flags: 0 }.replace_all(edit, &units("{\\rtf1 ")), 2);
            assert_eq!(get_text(edit), "{\\rtf1 x} {\\rtf1 x}\n");
        }
    }

    #[test]
    fn typing_a_search_extends_the_current_match() {
        unsafe {
            let edit = editor("ab abc abcd");
            for (what, expected) in [("a\0", 0), ("ab\0", 0), ("abc\0", 3), ("abcd\0", 7), ("ab\0", 7)] {
                assert!(Query { what: &units(what), flags: 0 }.select_current(edit));
                assert_eq!(selection(edit).cpMin, expected, "{what}");
            }
        }
    }

    /// Digita como o loop de mensagens do app faria.
    unsafe fn type_text(edit: HWND, text: &str) {
        for unit in text.encode_utf16() {
            let mut msg: MSG = zeroed();
            (msg.message, msg.wParam) = (WM_CHAR, unit as usize);
            split_typing(edit, &msg);
            send(edit, WM_CHAR, unit as usize, 1);
        }
    }

    unsafe fn undo_all(edit: HWND) -> Vec<String> {
        let mut steps = Vec::new();
        while send(edit, EM_CANUNDO, 0, 0) != 0 {
            send(edit, EM_UNDO, 0, 0);
            steps.push(get_text(edit));
        }
        steps
    }

    #[test]
    fn typing_is_undone_word_by_word() {
        unsafe {
            let edit = editor("");
            type_text(edit, "um dois  três 😀 fim");
            assert_eq!(undo_all(edit), ["um dois  três 😀 ", "um dois  três ", "um dois  ", "um ", ""]);
            while send(edit, EM_CANREDO, 0, 0) != 0 {
                send(edit, EM_REDO, 0, 0);
            }
            assert_eq!(get_text(edit), "um dois  três 😀 fim");
        }
    }

    #[test]
    fn undo_history_is_long() {
        unsafe {
            let edit = editor("");
            type_text(edit, &"a ".repeat(3000));
            assert_eq!(undo_all(edit).len(), 3000);
        }
    }

    /// Salvar e recarregar do disco não podem apagar o que veio antes.
    #[test]
    fn undo_goes_past_saving_and_reloading() {
        unsafe {
            let edit = editor("início ");
            send(edit, EM_SETSEL, 100, 100);
            type_text(edit, "um dois");
            send(edit, EM_SETMODIFY, 0, 0); // salvar
            send(edit, EM_UNDO, 0, 0);
            assert_ne!(send(edit, EM_GETMODIFY, 0, 0), 0, "desfazer depois de salvar é uma alteração");
            send(edit, EM_REDO, 0, 0);
            reload_text(edit, "início um dois três");
            reload_text(edit, "outra coisa");
            let steps = ["início um dois três", "início um dois", "início um ", "início "];
            assert_eq!(undo_all(edit), steps);
        }
    }

    #[test]
    fn reload_replaces_only_what_changed() {
        unsafe {
            let edit = editor("linha 1\nlinha 2\n");
            assert_eq!(reload_text(edit, "linha 1\nlinha 2\nlinha 3\n"), 8);
            assert_eq!(reload_text(edit, "linha 1\nlinha 2\nlinha 3\n"), 0);
            // Emojis que só diferem numa das metades do par.
            for (old, new) in [("a😀b", "a😁b"), ("😀", "🐀"), ("😀😀", "😀"), ("aa", "aaa")] {
                let edit = editor(old);
                reload_text(edit, new);
                assert_eq!(get_text(edit), new);
                send(edit, EM_UNDO, 0, 0);
                assert_eq!(get_text(edit), old);
            }
        }
    }

    #[test]
    fn reload_can_be_undone() {
        unsafe {
            for (old, new) in [("antigo\n", "novo\ntexto\n"), ("antigo", ""), ("", "novo"), ("a\n\n", "{\\rtf1 a}\n\n\n")] {
                let edit = editor(old);
                reload_text(edit, new);
                assert_eq!(get_text(edit), new);
                assert_eq!(send(edit, EM_GETMODIFY, 0, 0), 0);
                send(edit, EM_UNDO, 0, 0);
                assert_eq!(get_text(edit), old);
                assert_ne!(send(edit, EM_GETMODIFY, 0, 0), 0, "desfazer a recarga precisa contar como alteração");
            }
        }
    }

    #[test]
    fn replace_selection_only_touches_matches() {
        unsafe {
            let edit = editor("um dois um");
            let what = units("um\0");
            let query = Query { what: &what, flags: 0 };
            send(edit, EM_SETSEL, 3, 7);
            query.replace_selection(edit, &units("X"));
            assert_eq!(get_text(edit), "um dois um");
            send(edit, EM_SETSEL, 0, 2);
            query.replace_selection(edit, &units("X"));
            assert_eq!(get_text(edit), "X dois um");
        }
    }
}
