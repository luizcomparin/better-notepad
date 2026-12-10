//! Operações sobre um editor Scintilla.
//!
//! Dentro dele o texto é UTF-8 com "\r\n" (assim o que se copia serve a qualquer programa do
//! Windows); fora, é `str` com '\n'. Posições são em bytes do texto interno.

use super::{highlight, send};
use crate::images;
use crate::markdown::Kind;
use crate::scintilla::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_INSERT, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub start: isize,
    pub end: isize,
}

impl Range {
    pub fn caret(position: isize) -> Range {
        Range { start: position, end: position }
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

#[derive(Clone, Copy, Default)]
pub struct EditorColors {
    pub background: COLORREF,
    pub text: COLORREF,
    pub selection: COLORREF,
    pub selection_text: COLORREF,
}

pub unsafe fn create(parent: HWND, style: u32) -> HWND {
    // Registrar de novo só falha, sem efeito.
    Scintilla_RegisterClasses(GetModuleHandleW(null()));
    let edit = CreateWindowExW(
        0, w!("Scintilla"), null(), style | WS_VSCROLL | WS_HSCROLL | WS_TABSTOP,
        0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null(),
    );
    send(edit, SCI_SETCODEPAGE, SC_CP_UTF8, 0);
    send(edit, SCI_USEPOPUP, 0, 0);
    // Sem seleção, Ctrl+C e Ctrl+X pegam a linha inteira, como no VS Code.
    for (key, command) in [(b'C', SCI_COPYALLOWLINE), (b'X', SCI_CUTALLOWLINE)] {
        send(edit, SCI_ASSIGNCMDKEY, key as usize | SCMOD_CTRL << 16, command as isize);
    }
    send(edit, SCI_SETCOMMANDEVENTS, 0, 0);
    send(edit, SCI_SETMODEVENTMASK, SC_MOD_INSERTTEXT | SC_MOD_DELETETEXT, 0);
    for margin in 0..5 {
        send(edit, SCI_SETMARGINWIDTHN, margin, 0);
    }
    send(edit, SCI_SETSCROLLWIDTH, 1, 0);
    send(edit, SCI_SETSCROLLWIDTHTRACKING, 1, 0);
    send(edit, SCI_SETMULTIPLESELECTION, 1, 0);
    send(edit, SCI_SETADDITIONALSELECTIONTYPING, 1, 0);
    send(edit, SCI_SETMULTIPASTE, SC_MULTIPASTE_EACH, 0);
    send(edit, SCI_SETRECTANGULARSELECTIONMODIFIER, SCMOD_ALT, 0);
    send(edit, SCI_SETVIRTUALSPACEOPTIONS, SCVS_RECTANGULARSELECTION, 0);
    // Parar o mouse sobre um selo de imagem mostra a miniatura (SCN_DWELLSTART).
    send(edit, SCI_SETMOUSEDWELLTIME, 400, 0);
    // Começa vazio e salvo; um handle reaproveitado não herda o resumo de outro editor.
    set_saved(edit);
    edit
}

pub unsafe fn set_wrap(edit: HWND, wrap: bool) {
    send(edit, SCI_SETWRAPMODE, if wrap { SC_WRAP_WORD } else { 0 }, 0);
}

pub unsafe fn set_margin(edit: HWND, pixels: i32) {
    send(edit, SCI_SETMARGINLEFT, 0, pixels as isize);
    send(edit, SCI_SETMARGINRIGHT, 0, pixels as isize);
}

/// Fonte, zoom (em %) e cores. Não mexe no texto nem no histórico.
pub unsafe fn set_style(edit: HWND, font: &Font, zoom: i32, colors: &EditorColors) {
    let len = font.log.lfFaceName.iter().position(|&u| u == 0).unwrap_or(32);
    let face = String::from_utf16_lossy(&font.log.lfFaceName[..len]) + "\0";
    let style = |msg, value: isize| unsafe { send(edit, msg, STYLE_DEFAULT, value) };
    style(SCI_STYLESETFONT, face.as_ptr() as isize);
    // Em centésimos de ponto.
    style(SCI_STYLESETSIZEFRACTIONAL, (font.decipoints * 10 * zoom / 100).max(100) as isize);
    style(SCI_STYLESETWEIGHT, font.log.lfWeight.clamp(1, 999) as isize);
    style(SCI_STYLESETITALIC, (font.log.lfItalic != 0) as isize);
    style(SCI_STYLESETCHARACTERSET, font.log.lfCharSet as isize);
    style(SCI_STYLESETFORE, colors.text as isize);
    style(SCI_STYLESETBACK, colors.background as isize);
    send(edit, SCI_STYLECLEARALL, 0, 0);
    // A largura da rolagem horizontal só cresce; recomeça para o novo tamanho de letra.
    send(edit, SCI_SETSCROLLWIDTH, 1, 0);
    let element = |element, color: COLORREF| unsafe {
        send(edit, SCI_SETELEMENTCOLOUR, element, (color | 0xFF00_0000) as isize);
    };
    for id in [SC_ELEMENT_SELECTION_BACK, SC_ELEMENT_SELECTION_ADDITIONAL_BACK, SC_ELEMENT_SELECTION_INACTIVE_BACK] {
        element(id, colors.selection);
    }
    for id in [SC_ELEMENT_SELECTION_TEXT, SC_ELEMENT_SELECTION_ADDITIONAL_TEXT, SC_ELEMENT_SELECTION_INACTIVE_TEXT] {
        element(id, colors.selection_text);
    }
    element(SC_ELEMENT_CARET, colors.text);
    element(SC_ELEMENT_CARET_ADDITIONAL, colors.text);
}

// ---------- Alterações e desfazer ----------

// O Scintilla sabe se houve edição desde o ponto salvo, mas não se o texto voltou a ser o
// mesmo (escrever e apagar tudo, por exemplo). Por isso guardamos o tamanho e um hash do
// texto salvo e comparamos. Há também alterações que não são de texto (mudar a codificação,
// rascunho restaurado, arquivo excluído): essas ficam em GWLP_USERDATA.

/// Resumo do texto salvo de cada editor.
struct Baseline {
    len: usize,
    hash: u64,
}

thread_local! {
    static BASELINES: RefCell<HashMap<isize, Baseline>> = RefCell::new(HashMap::new());
}

unsafe fn text_hash(edit: HWND) -> u64 {
    let len = length(edit);
    let mut hasher = DefaultHasher::new();
    if len > 0 {
        let pointer = send(edit, SCI_GETRANGEPOINTER, 0, len as isize) as *const u8;
        hasher.write(std::slice::from_raw_parts(pointer, len));
    }
    hasher.finish()
}

pub unsafe fn is_modified(edit: HWND) -> bool {
    if GetWindowLongPtrW(edit, GWLP_USERDATA) != 0 {
        return true;
    }
    if send(edit, SCI_GETMODIFY, 0, 0) == 0 {
        return false;
    }
    // Só com o mesmo tamanho é preciso ler o texto, o que é raro e rápido.
    let len = length(edit);
    let saved = BASELINES.with_borrow(|all| all.get(&(edit as isize)).map(|b| (b.len, b.hash)));
    saved.is_none_or(|(saved, hash)| saved != len || text_hash(edit) != hash)
}

/// O editor foi destruído.
pub fn forget(edit: HWND) {
    BASELINES.with_borrow_mut(|all| all.remove(&(edit as isize)));
}

/// Marca como alterado mesmo que o texto seja o do último salvamento.
pub unsafe fn force_modified(edit: HWND) {
    SetWindowLongPtrW(edit, GWLP_USERDATA, 1);
}

/// O texto atual passa a ser o salvo.
pub unsafe fn set_saved(edit: HWND) {
    SetWindowLongPtrW(edit, GWLP_USERDATA, 0);
    send(edit, SCI_SETSAVEPOINT, 0, 0);
    let baseline = Baseline { len: length(edit), hash: text_hash(edit) };
    BASELINES.with_borrow_mut(|all| all.insert(edit as isize, baseline));
}

/// Esvazia o histórico sem mudar o estado de alteração.
pub unsafe fn forget_history(edit: HWND) {
    let modified = is_modified(edit);
    send(edit, SCI_EMPTYUNDOBUFFER, 0, 0);
    if modified {
        force_modified(edit);
    }
}

/// Faz de `f` um único passo de desfazer.
unsafe fn one_step<R>(edit: HWND, f: impl FnOnce() -> R) -> R {
    send(edit, SCI_BEGINUNDOACTION, 0, 0);
    let result = f();
    send(edit, SCI_ENDUNDOACTION, 0, 0);
    result
}

/// Prepara o editor para uma tecla. Devolve `false` se ela não deve chegar até ele.
///
/// - Ctrl+letra sem função inseriria um caractere de controle no texto.
/// - Sozinho, o Scintilla junta toda a digitação contínua num só passo de desfazer;
///   aqui ela é separada em palavras e nas pausas.
pub unsafe fn before_key(edit: HWND, msg: &MSG) -> bool {
    thread_local! {
        static LAST: Cell<(bool, Option<Instant>)> = const { Cell::new((false, None)) };
    }
    const PAUSE: Duration = Duration::from_secs(1);
    let space = match msg.message {
        // Enter, Tab e Backspace já foram tratados em WM_KEYDOWN.
        WM_CHAR if msg.wParam < 32 || msg.wParam == 127 => {
            LAST.set((true, Some(Instant::now())));
            return false;
        }
        WM_CHAR => char::from_u32(msg.wParam as u32).is_some_and(char::is_whitespace),
        WM_KEYDOWN if msg.wParam as u16 == VK_DELETE => false,
        _ => return true,
    };
    let now = Instant::now();
    let (after_space, last) = LAST.replace((space, Some(now)));
    if last.is_none_or(|last| now - last > PAUSE) || (after_space && !space) {
        one_step(edit, || ());
    }
    true
}

// ---------- Texto ----------

fn to_internal(text: &str) -> String {
    text.replace('\n', "\r\n")
}

fn to_external(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n")
}

pub unsafe fn length(edit: HWND) -> usize {
    send(edit, SCI_GETLENGTH, 0, 0) as usize
}

/// Cópia de um trecho do texto interno.
unsafe fn bytes(edit: HWND, range: Range) -> Vec<u8> {
    let len = (range.end - range.start).max(0);
    if len == 0 {
        return Vec::new();
    }
    let pointer = send(edit, SCI_GETRANGEPOINTER, range.start as usize, len) as *const u8;
    std::slice::from_raw_parts(pointer, len as usize).to_vec()
}

unsafe fn all_bytes(edit: HWND) -> Vec<u8> {
    bytes(edit, Range { start: 0, end: length(edit) as isize })
}

pub unsafe fn get_text(edit: HWND) -> String {
    to_external(&all_bytes(edit))
}

/// Começo do texto, suficiente para dar nome à aba.
pub unsafe fn beginning(edit: HWND) -> String {
    to_external(&bytes(edit, Range { start: 0, end: length(edit).min(600) as isize }))
}

/// Carrega um documento: sem histórico, sem alterações e com o cursor no início.
pub unsafe fn set_text(edit: HWND, text: &str) {
    let text = to_internal(text);
    let events = send(edit, SCI_GETMODEVENTMASK, 0, 0);
    send(edit, SCI_SETMODEVENTMASK, 0, 0);
    send(edit, SCI_SETUNDOCOLLECTION, 0, 0);
    send(edit, SCI_CLEARALL, 0, 0);
    send(edit, SCI_APPENDTEXT, text.len(), text.as_ptr() as isize);
    send(edit, SCI_SETUNDOCOLLECTION, 1, 0);
    send(edit, SCI_EMPTYUNDOBUFFER, 0, 0);
    send(edit, SCI_SETSCROLLWIDTH, 1, 0);
    set_saved(edit);
    select(edit, Range::caret(0));
    send(edit, SCI_SETMODEVENTMASK, events as usize, 0);
}

unsafe fn replace(edit: HWND, range: Range, with: &[u8]) {
    send(edit, SCI_SETTARGETRANGE, range.start as usize, range.end);
    send(edit, SCI_REPLACETARGET, with.len(), with.as_ptr() as isize);
}

/// Troca o texto mantendo cursor, rolagem e histórico de desfazer. Só o trecho diferente é
/// substituído, para recargas seguidas (um log, por exemplo) ocuparem pouca memória.
/// Devolve o tamanho do que ficou guardado no histórico.
pub unsafe fn reload_text(edit: HWND, text: &str) -> usize {
    let changed = change_text(edit, text);
    set_saved(edit);
    changed
}

/// Como `reload_text`, mas o texto continua alterado: é uma edição como outra qualquer.
pub unsafe fn change_text(edit: HWND, text: &str) -> usize {
    let old = all_bytes(edit);
    let new = to_internal(text).into_bytes();
    let (start, end) = common_ends(&old, &new);
    let (removed, inserted) = (old.len() - end - start, &new[start..new.len() - end]);
    if removed > 0 || !inserted.is_empty() {
        let (anchor, caret) = (send(edit, SCI_GETANCHOR, 0, 0), send(edit, SCI_GETCURRENTPOS, 0, 0));
        let line = send(edit, SCI_GETFIRSTVISIBLELINE, 0, 0);
        one_step(edit, || replace(edit, Range { start: start as isize, end: (old.len() - end) as isize }, inserted));
        let last = new.len() as isize;
        send(edit, SCI_SETSELECTION, caret.min(last) as usize, anchor.min(last));
        send(edit, SCI_SETFIRSTVISIBLELINE, line as usize, 0);
    }
    removed + inserted.len()
}

/// Quantos bytes iguais há no começo e no fim, sem partir um caractere nem um "\r\n".
fn common_ends(old: &[u8], new: &[u8]) -> (usize, usize) {
    let splits = |text: &[u8], at: usize| {
        at > 0 && at < text.len() && (text[at] & 0xC0 == 0x80 || (text[at - 1] == b'\r' && text[at] == b'\n'))
    };
    let mut start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    while splits(old, start) || splits(new, start) {
        start -= 1;
    }
    let mut end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    while splits(old, old.len() - end) || splits(new, new.len() - end) {
        end -= 1;
    }
    (start, end)
}

/// Insere texto no lugar da seleção, com desfazer.
pub unsafe fn insert(edit: HWND, text: &str) {
    let text = to_internal(text) + "\0";
    around_badges(edit, false, || one_step(edit, || send(edit, SCI_REPLACESEL, 0, text.as_ptr() as isize)));
}

/// Insere em `position` e põe o cursor logo depois, num só passo de desfazer.
pub unsafe fn insert_at(edit: HWND, position: isize, text: &str) {
    let text = to_internal(text);
    let position = position.clamp(0, length(edit) as isize);
    one_step(edit, || replace(edit, Range::caret(position), text.as_bytes()));
    select(edit, Range::caret(position + text.len() as isize));
    send(edit, SCI_SCROLLCARET, 0, 0);
}

// ---------- Selos de imagem ----------

// Um selo é uma referência `![título](caminho)` com o `[` e o `](caminho)` invisíveis (ver
// `highlight`). O Scintilla protege texto invisível: o cursor pula por cima, e apagar, recortar ou
// digitar sobre uma seleção que o contenha simplesmente não acontece. Aqui o selo passa a se
// comportar como um bloco: Backspace e Delete o apagam inteiro, e uma seleção que pegue parte dele
// passa a pegá-lo inteiro. Tudo pelo desfazer comum, então Ctrl+Z traz o selo de volta.

/// Um selo no texto. Posições do texto interno.
pub struct Badge {
    pub range: Range,
    pub title: Range,
    /// O que está entre os parênteses, como escrito.
    pub target: String,
}

unsafe fn kind_at(edit: HWND, position: isize) -> Kind {
    if position < 0 {
        return Kind::Text;
    }
    let style = send(edit, SCI_GETSTYLEAT, position as usize, 0) as usize;
    Kind::ALL.get(style).copied().unwrap_or(Kind::Text)
}

/// O selo do caractere em `position`.
pub unsafe fn badge_at(edit: HWND, position: isize) -> Option<Badge> {
    if !kind_at(edit, position).is_image() {
        return None;
    }
    let line = send(edit, SCI_LINEFROMPOSITION, position as usize, 0) as usize;
    let start = send(edit, SCI_POSITIONFROMLINE, line, 0);
    let text = bytes(edit, Range { start, end: send(edit, SCI_GETLINEENDPOSITION, line, 0) });
    let offset = (position - start) as usize;
    let found = images::all(&text).into_iter().find(|r| r.start <= offset && offset < r.end)?;
    let at = |i: usize| start + i as isize;
    Some(Badge {
        range: Range { start: at(found.start), end: at(found.end) },
        title: Range { start: at(found.title.start), end: at(found.title.end) },
        target: String::from_utf8_lossy(&text[found.target]).into_owned(),
    })
}

/// Teclas que mexeriam num selo. Devolve `true` se a tecla já foi tratada.
pub unsafe fn badge_key(edit: HWND, msg: &MSG) -> bool {
    let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
    let key = msg.wParam as u16;
    let cut = (down(VK_CONTROL) && key == b'X' as u16) || (down(VK_SHIFT) && key == VK_DELETE);
    let edits = match msg.message {
        WM_CHAR => msg.wParam >= 32 && msg.wParam != 127,
        WM_KEYDOWN => {
            matches!(key, VK_BACK | VK_DELETE | VK_RETURN | VK_TAB)
                || cut
                || (down(VK_CONTROL) && key == b'V' as u16)
                || (down(VK_SHIFT) && key == VK_INSERT)
        }
        _ => false,
    };
    if !edits {
        return false;
    }
    let single = send(edit, SCI_GETSELECTIONS, 0, 0) == 1 && selection(edit).is_empty();
    if msg.message == WM_KEYDOWN && single && !cut && (key == VK_BACK || key == VK_DELETE) {
        return erase_badge(edit, key == VK_BACK);
    }
    if !take_whole_badges(edit, cut) {
        return false;
    }
    with_badges_revealed(edit, || {
        TranslateMessage(msg);
        DispatchMessageW(msg);
    });
    true
}

/// Backspace ou Delete encostado num selo apaga o selo inteiro. Devolve `false` se não há selo.
unsafe fn erase_badge(edit: HWND, backward: bool) -> bool {
    let caret = selection(edit).start;
    let neighbor = if backward { caret - 1 } else { caret };
    if !matches!(kind_at(edit, neighbor), Kind::ImageIcon | Kind::ImageHidden) {
        return false;
    }
    if let Some(badge) = badge_at(edit, neighbor) {
        // Com o cursor na borda de dentro do título, a tecla não faz nada: apagaria o escondido.
        if caret == if backward { badge.range.end } else { badge.range.start } {
            let range = badge.range;
            one_step(edit, || send(edit, SCI_DELETERANGE, range.start as usize, range.end - range.start));
            select(edit, Range::caret(range.start));
        }
    }
    true
}

/// Estende as seleções que pegam parte de um selo para o selo inteiro. Devolve se alguma pega um
/// selo; com `whole_line`, uma seleção vazia vale pela linha (Ctrl+X sem seleção recorta a linha).
unsafe fn take_whole_badges(edit: HWND, whole_line: bool) -> bool {
    let mut any = false;
    let rectangle = send(edit, SCI_SELECTIONISRECTANGLE, 0, 0) != 0;
    for n in 0..send(edit, SCI_GETSELECTIONS, 0, 0) as usize {
        let (anchor, caret) = (send(edit, SCI_GETSELECTIONNANCHOR, n, 0), send(edit, SCI_GETSELECTIONNCARET, n, 0));
        let (mut start, mut end) = (anchor.min(caret), anchor.max(caret));
        if start == end {
            if whole_line {
                let line = send(edit, SCI_LINEFROMPOSITION, start as usize, 0) as usize;
                let lines = Range { start: send(edit, SCI_POSITIONFROMLINE, line, 0), end: send(edit, SCI_GETLINEENDPOSITION, line, 0) };
                any |= has_badge_text(edit, lines);
            }
            continue;
        }
        // Mexer só no título de um selo é editar texto comum.
        let (first, last) = (start, end);
        let in_title = |badge: &Badge| badge.title.start <= first && last <= badge.title.end;
        if !rectangle {
            if let Some(badge) = badge_at(edit, start).filter(|b| b.range.start < start && !in_title(b)) {
                start = badge.range.start;
            }
            if let Some(badge) = badge_at(edit, end - 1).filter(|b| end < b.range.end && !in_title(b)) {
                end = badge.range.end;
            }
            let (anchor, caret) = if caret >= anchor { (start, end) } else { (end, start) };
            send(edit, SCI_SETSELECTIONNANCHOR, n, anchor);
            send(edit, SCI_SETSELECTIONNCARET, n, caret);
        }
        any |= has_badge_text(edit, Range { start, end });
    }
    any
}

/// O trecho tem algo que pode ser um selo. Sem copiar o texto.
unsafe fn has_badge_text(edit: HWND, range: Range) -> bool {
    let len = (range.end - range.start).max(0) as usize;
    if len < 2 {
        return false;
    }
    let pointer = send(edit, SCI_GETRANGEPOINTER, range.start as usize, len as isize) as *const u8;
    std::slice::from_raw_parts(pointer, len).windows(2).any(|pair| pair == b"![")
}

/// Faz `f` com os selos à mostra, para o Scintilla aceitar apagá-los. Volta a escondê-los antes
/// do próximo desenho.
unsafe fn with_badges_revealed<R>(edit: HWND, f: impl FnOnce() -> R) -> R {
    highlight::reveal_badges(edit, true);
    let result = f();
    highlight::reveal_badges(edit, false);
    result
}

/// Faz `f` (recortar, colar, excluir) tratando os selos da seleção como blocos.
pub unsafe fn around_badges<R>(edit: HWND, whole_line: bool, f: impl FnOnce() -> R) -> R {
    if take_whole_badges(edit, whole_line) {
        with_badges_revealed(edit, f)
    } else {
        f()
    }
}

// ---------- Seleção e linhas ----------

/// Seleção principal.
pub unsafe fn selection(edit: HWND) -> Range {
    Range { start: send(edit, SCI_GETSELECTIONSTART, 0, 0), end: send(edit, SCI_GETSELECTIONEND, 0, 0) }
}

/// Seleciona e rola até lá. Desfaz os cursores extras.
pub unsafe fn select(edit: HWND, range: Range) {
    send(edit, SCI_SETSEL, range.start as usize, range.end);
}

/// Linhas inteiras que contêm a seleção principal (sem a quebra da última), seu texto
/// interno e a seleção contada a partir delas.
pub unsafe fn lines_with_selection(edit: HWND) -> (Range, String, Range) {
    let selection = selection(edit);
    let first = send(edit, SCI_LINEFROMPOSITION, selection.start as usize, 0);
    let last = send(edit, SCI_LINEFROMPOSITION, selection.end as usize, 0);
    let lines = Range {
        start: send(edit, SCI_POSITIONFROMLINE, first as usize, 0),
        end: send(edit, SCI_GETLINEENDPOSITION, last as usize, 0),
    };
    let text = String::from_utf8_lossy(&bytes(edit, lines)).into_owned();
    let relative = Range { start: selection.start - lines.start, end: selection.end - lines.start };
    (lines, text, relative)
}

/// Troca `lines` por `text` num só passo de desfazer e seleciona de `anchor` a `caret`,
/// contados a partir do começo de `lines`.
pub unsafe fn replace_lines(edit: HWND, lines: Range, text: &str, anchor: usize, caret: usize) {
    one_step(edit, || replace(edit, lines, text.as_bytes()));
    send(edit, SCI_SETSEL, lines.start as usize + anchor, (lines.start as usize + caret) as isize);
}

pub unsafe fn selected_text(edit: HWND) -> String {
    to_external(&bytes(edit, selection(edit)))
}

pub unsafe fn text_in(edit: HWND, range: Range) -> String {
    to_external(&bytes(edit, range))
}

/// Linha e coluna do cursor, contando linhas do arquivo e não as da quebra automática.
pub unsafe fn caret_position(edit: HWND) -> (usize, usize) {
    let caret = selection(edit).start;
    let line = send(edit, SCI_LINEFROMPOSITION, caret as usize, 0);
    let start = send(edit, SCI_POSITIONFROMLINE, line as usize, 0);
    let column = send(edit, SCI_COUNTCHARACTERS, start as usize, caret);
    (line as usize + 1, column as usize + 1)
}

pub unsafe fn line_count(edit: HWND) -> usize {
    send(edit, SCI_GETLINECOUNT, 0, 0) as usize
}

/// `line` começa em 1.
pub unsafe fn go_to_line(edit: HWND, line: usize) {
    select(edit, Range::caret(send(edit, SCI_POSITIONFROMLINE, line - 1, 0)));
}

/// Linhas inteiras tocadas pela seleção principal, sem a quebra final.
unsafe fn selected_lines(edit: HWND) -> (usize, usize) {
    let sel = selection(edit);
    let first = send(edit, SCI_LINEFROMPOSITION, sel.start as usize, 0) as usize;
    let last = send(edit, SCI_LINEFROMPOSITION, sel.end as usize, 0) as usize;
    // Seleção que termina no começo de uma linha não inclui essa linha.
    let ends_at_start = send(edit, SCI_POSITIONFROMLINE, last, 0) == sel.end;
    (first, if last > first && ends_at_start { last - 1 } else { last })
}

/// Move as linhas da seleção, mantendo o cursor no mesmo ponto delas.
pub unsafe fn move_lines(edit: HWND, down: bool) {
    let (first, last) = selected_lines(edit);
    if if down { last + 1 >= line_count(edit) } else { first == 0 } {
        return;
    }
    let start = send(edit, SCI_POSITIONFROMLINE, first, 0);
    let (anchor, caret) = (send(edit, SCI_GETANCHOR, 0, 0) - start, send(edit, SCI_GETCURRENTPOS, 0, 0) - start);
    send(edit, if down { SCI_MOVESELECTEDLINESDOWN } else { SCI_MOVESELECTEDLINESUP }, 0, 0);
    let start = send(edit, SCI_POSITIONFROMLINE, if down { first + 1 } else { first - 1 }, 0);
    let end = length(edit) as isize;
    send(edit, SCI_SETSELECTION, (start + caret).min(end) as usize, (start + anchor).min(end));
    send(edit, SCI_SCROLLCARET, 0, 0);
}

pub unsafe fn duplicate_lines(edit: HWND, down: bool) {
    let (first, last) = selected_lines(edit);
    let start = send(edit, SCI_POSITIONFROMLINE, first, 0);
    let end = send(edit, SCI_GETLINEENDPOSITION, last, 0);
    let mut copy = b"\r\n".to_vec();
    copy.extend(bytes(edit, Range { start, end }));
    let (anchor, caret) = (send(edit, SCI_GETANCHOR, 0, 0), send(edit, SCI_GETCURRENTPOS, 0, 0));
    one_step(edit, || replace(edit, Range::caret(end), &copy));
    let moved = if down { copy.len() as isize } else { 0 };
    send(edit, SCI_SETSELECTION, (caret + moved) as usize, anchor + moved);
    send(edit, SCI_SCROLLCARET, 0, 0);
}

pub unsafe fn delete_lines(edit: HWND) {
    let (first, last) = selected_lines(edit);
    let mut start = send(edit, SCI_POSITIONFROMLINE, first, 0);
    let mut end = send(edit, SCI_POSITIONFROMLINE, last + 1, 0);
    if last + 1 >= line_count(edit) {
        // A última linha não tem quebra depois: sai a de antes.
        end = length(edit) as isize;
        if first > 0 {
            start = send(edit, SCI_GETLINEENDPOSITION, first - 1, 0);
        }
    }
    one_step(edit, || send(edit, SCI_DELETERANGE, start as usize, end - start));
    select(edit, Range::caret(start));
}

pub unsafe fn select_line(edit: HWND) {
    let (first, last) = selected_lines(edit);
    let start = send(edit, SCI_POSITIONFROMLINE, first, 0);
    let mut end = send(edit, SCI_POSITIONFROMLINE, last + 1, 0);
    // Repetir o comando estende para a linha seguinte.
    if (Range { start, end }) == selection(edit) && last + 2 <= line_count(edit) {
        end = send(edit, SCI_POSITIONFROMLINE, last + 2, 0);
    }
    select(edit, Range { start, end: if end < start { length(edit) as isize } else { end } });
}

pub unsafe fn insert_line(edit: HWND, below: bool) {
    let line = send(edit, SCI_LINEFROMPOSITION, send(edit, SCI_GETCURRENTPOS, 0, 0) as usize, 0) as usize;
    one_step(edit, || {
        if below {
            send(edit, SCI_LINEEND, 0, 0);
            send(edit, SCI_NEWLINE, 0, 0);
        } else {
            let start = send(edit, SCI_POSITIONFROMLINE, line, 0);
            send(edit, SCI_INSERTTEXT, start as usize, c"\r\n".as_ptr() as isize);
            select(edit, Range::caret(start));
        }
    });
}

// ---------- Vários cursores ----------

pub unsafe fn has_many_cursors(edit: HWND) -> bool {
    send(edit, SCI_GETSELECTIONS, 0, 0) > 1 || send(edit, SCI_SELECTIONISRECTANGLE, 0, 0) != 0
}

/// Volta a um cursor só, o principal.
pub unsafe fn single_cursor(edit: HWND) {
    let (anchor, caret) = (send(edit, SCI_GETANCHOR, 0, 0), send(edit, SCI_GETCURRENTPOS, 0, 0));
    send(edit, SCI_SETSELECTION, caret as usize, anchor);
}

/// Ctrl+D: seleciona a palavra sob o cursor e, repetindo, as próximas iguais. Como no VS Code,
/// partir do cursor procura palavras inteiras; partir de uma seleção, qualquer trecho igual.
pub unsafe fn add_next_match(edit: HWND) {
    thread_local! {
        /// Palavra que o próprio comando selecionou.
        static WORD: Cell<Option<(HWND, Range)>> = const { Cell::new(None) };
    }
    let before = selection(edit);
    if send(edit, SCI_GETSELECTIONS, 0, 0) == 1 {
        let whole = before.is_empty() || WORD.get() == Some((edit, before));
        let flags = SCFIND_MATCHCASE | if whole { SCFIND_WHOLEWORD } else { 0 };
        send(edit, SCI_SETSEARCHFLAGS, flags as usize, 0);
    }
    send(edit, SCI_TARGETWHOLEDOCUMENT, 0, 0);
    send(edit, SCI_MULTIPLESELECTADDNEXT, 0, 0);
    if before.is_empty() {
        WORD.set(Some((edit, selection(edit))));
    }
    send(edit, SCI_SCROLLCARET, 0, 0);
}

/// Ctrl+Shift+L: todas as ocorrências de uma vez.
pub unsafe fn select_all_matches(edit: HWND) {
    let whole = selection(edit).is_empty();
    if whole {
        add_next_match(edit);
    }
    if selection(edit).is_empty() {
        return;
    }
    let flags = SCFIND_MATCHCASE | if whole { SCFIND_WHOLEWORD } else { 0 };
    send(edit, SCI_SETSEARCHFLAGS, flags as usize, 0);
    send(edit, SCI_TARGETWHOLEDOCUMENT, 0, 0);
    send(edit, SCI_MULTIPLESELECTADDEACH, 0, 0);
}

/// Mais um cursor na linha acima ou abaixo dos que já existem, na mesma coluna.
pub unsafe fn add_cursor(edit: HWND, down: bool) {
    let count = send(edit, SCI_GETSELECTIONS, 0, 0) as usize;
    let carets = (0..count).map(|n| unsafe { send(edit, SCI_GETSELECTIONNCARET, n, 0) } as usize);
    // A maior coluna: passar por uma linha curta não desloca os cursores seguintes.
    let column = carets.clone().map(|caret| unsafe { send(edit, SCI_GETCOLUMN, caret, 0) }).max().unwrap_or(0);
    let lines = carets.map(|caret| unsafe { send(edit, SCI_LINEFROMPOSITION, caret, 0) } as usize);
    let line = if down { lines.max().map(|l| l + 1) } else { lines.min().and_then(|l| l.checked_sub(1)) };
    if let Some(line) = line.filter(|&line| line < line_count(edit)) {
        let position = send(edit, SCI_FINDCOLUMN, line, column);
        send(edit, SCI_ADDSELECTION, position as usize, position);
        send(edit, SCI_SCROLLCARET, 0, 0);
    }
}

/// Desfaz o último cursor acrescentado.
pub unsafe fn drop_last_cursor(edit: HWND) {
    let count = send(edit, SCI_GETSELECTIONS, 0, 0);
    if count > 1 {
        send(edit, SCI_DROPSELECTIONN, count as usize - 1, 0);
        send(edit, SCI_SCROLLCARET, 0, 0);
    }
}

// ---------- Localizar e substituir ----------

#[derive(Clone, Copy)]
pub struct Query<'a> {
    pub what: &'a str,
    /// SCFIND_MATCHCASE e SCFIND_WHOLEWORD.
    pub flags: u32,
}

impl Query<'_> {
    /// Busca para trás quando `from > to`.
    unsafe fn find(self, edit: HWND, from: isize, to: isize) -> Option<Range> {
        if self.what.is_empty() {
            return None;
        }
        send(edit, SCI_SETSEARCHFLAGS, self.flags as usize, 0);
        send(edit, SCI_SETTARGETRANGE, from as usize, to);
        let start = send(edit, SCI_SEARCHINTARGET, self.what.len(), self.what.as_ptr() as isize);
        let end = send(edit, SCI_GETTARGETEND, 0, 0);
        (start >= 0 && end > start).then_some(Range { start, end })
    }

    unsafe fn select_first_of(edit: HWND, found: Option<Range>) -> bool {
        if let Some(range) = found {
            select(edit, range);
        }
        found.is_some()
    }

    /// Seleciona a próxima ocorrência, dando a volta no documento.
    pub unsafe fn select_next(self, edit: HWND, down: bool) -> bool {
        let (sel, end) = (selection(edit), length(edit) as isize);
        let found = if down {
            self.find(edit, sel.end, end).or_else(|| self.find(edit, 0, end))
        } else {
            self.find(edit, sel.start, 0).or_else(|| self.find(edit, end, 0))
        };
        Self::select_first_of(edit, found)
    }

    /// Seleciona a ocorrência a partir do início da seleção, para a busca durante a digitação.
    pub unsafe fn select_current(self, edit: HWND) -> bool {
        let (start, end) = (selection(edit).start, length(edit) as isize);
        Self::select_first_of(edit, self.find(edit, start, end).or_else(|| self.find(edit, 0, end)))
    }

    /// Troca a seleção, se ela for uma ocorrência.
    pub unsafe fn replace_selection(self, edit: HWND, with: &str) {
        let sel = selection(edit);
        if !sel.is_empty() && self.find(edit, sel.start, length(edit) as isize) == Some(sel) {
            one_step(edit, || replace(edit, sel, with.as_bytes()));
            select(edit, Range::caret(sel.start + with.len() as isize));
        }
    }

    /// Troca tudo numa única operação, para que um só Ctrl+Z desfaça.
    pub unsafe fn replace_all(self, edit: HWND, with: &str) -> usize {
        let text = all_bytes(edit);
        let mut matches: Vec<Range> = Vec::new();
        while let Some(range) = self.find(edit, matches.last().map_or(0, |m| m.end), text.len() as isize) {
            matches.push(range);
        }
        let (Some(first), Some(last)) = (matches.first(), matches.last()) else {
            return 0;
        };
        let mut replaced = Vec::new();
        let mut position = first.start;
        for range in &matches {
            replaced.extend_from_slice(&text[position as usize..range.start as usize]);
            replaced.extend_from_slice(with.as_bytes());
            position = range.end;
        }
        let caret = selection(edit).start;
        one_step(edit, || replace(edit, Range { start: first.start, end: last.end }, &replaced));
        // SCI_SETSEL corrige uma posição que tenha ficado no meio de um caractere.
        select(edit, Range::caret(caret.min(length(edit) as isize)));
        matches.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_formatting_is_one_undo_step() {
        use crate::markup::{apply, Action};
        unsafe {
            let edit = create(null_mut(), WS_POPUP);
            set_text(edit, "a\nbc d\ne");
            select(edit, Range { start: 3, end: 5 });
            let (lines, text, selection) = lines_with_selection(edit);
            assert_eq!((lines, text.as_str(), selection), (Range { start: 3, end: 7 }, "bc d", Range { start: 0, end: 2 }));
            let edited = apply(Action::Bold, &text, 0, 2, "\r\n");
            replace_lines(edit, lines, &edited.text, edited.anchor, edited.caret);
            assert_eq!(get_text(edit), "a\n**bc** d\ne");
            assert_eq!(selected_text(edit), "bc");
            send(edit, SCI_UNDO, 0, 0);
            assert_eq!(get_text(edit), "a\nbc d\ne");
            DestroyWindow(edit);
        }
    }

    /// Editor invisível, destruído junto com a thread do teste.
    unsafe fn editor(text: &str) -> HWND {
        release_modifiers();
        let edit = create(null_mut(), WS_POPUP);
        assert!(!edit.is_null());
        set_style(edit, &Font::default(), 100, &EditorColors::default());
        set_text(edit, text);
        edit
    }

    /// Teclas simuladas leem Ctrl, Shift e Alt do teclado de verdade (`GetKeyState`), aqui e no
    /// Scintilla. Um Ctrl preso no Windows transformava Delete em Ctrl+Delete e o teste falhava.
    /// Soltá-los no estado desta thread não mexe no teclado do usuário.
    unsafe fn release_modifiers() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT};
        let mut keys = [0u8; 256];
        GetKeyboardState(keys.as_mut_ptr());
        for key in [VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU] {
            keys[key as usize] = 0;
        }
        SetKeyboardState(keys.as_ptr());
    }

    unsafe fn undo(edit: HWND) -> String {
        send(edit, SCI_UNDO, 0, 0);
        get_text(edit)
    }

    /// Editor com selos pintados, como no app.
    unsafe fn badges(text: &str) -> HWND {
        let edit = editor(text);
        highlight::define_styles(edit, false, 0xFFFFFF, 0xEEEEEE);
        highlight::style_needed(edit, length(edit) as isize);
        edit
    }

    unsafe fn press(edit: HWND, message: u32, key: u16) -> bool {
        let msg = MSG { hwnd: edit, message, wParam: key as usize, ..zeroed() };
        badge_key(edit, &msg) || {
            DispatchMessageW(&msg);
            false
        }
    }

    #[test]
    fn badges_are_erased_whole_and_come_back_with_undo() {
        unsafe {
            let text = "a ![Foto](x.png) b";
            let edit = badges(text);
            let (start, end) = (2, 16);
            assert!(badge_at(edit, 5).is_some_and(|b| b.range == Range { start, end } && b.target == "x.png"));
            assert!(badge_at(edit, 0).is_none());

            // Sem o tratamento, o Scintilla não apaga nada: o texto escondido é protegido.
            select(edit, Range::caret(end));
            DispatchMessageW(&MSG { hwnd: edit, message: WM_KEYDOWN, wParam: VK_BACK as usize, ..zeroed() });
            assert_eq!(get_text(edit), text);

            assert!(press(edit, WM_KEYDOWN, VK_BACK));
            assert_eq!(get_text(edit), "a  b");
            assert_eq!(undo(edit), text);

            // O texto que volta com o desfazer é pintado no próximo desenho.
            highlight::style_needed(edit, length(edit) as isize);
            select(edit, Range::caret(start));
            assert!(press(edit, WM_KEYDOWN, VK_DELETE));
            assert_eq!(get_text(edit), "a  b");
            assert_eq!(undo(edit), text);

            // Na borda de dentro do título, a tecla não apaga o que está escondido.
            highlight::style_needed(edit, length(edit) as isize);
            select(edit, Range::caret(4));
            assert!(press(edit, WM_KEYDOWN, VK_BACK));
            assert_eq!(get_text(edit), text);
            // No meio do título, é texto comum.
            select(edit, Range::caret(5));
            assert!(!press(edit, WM_KEYDOWN, VK_BACK));
            assert_eq!(get_text(edit), "a ![oto](x.png) b");
            DestroyWindow(edit);
        }
    }

    #[test]
    fn selections_take_whole_badges() {
        unsafe {
            let text = "a ![Foto](x.png) b";
            let edit = badges(text);
            // Do "a" até o meio do título: leva o selo inteiro.
            select(edit, Range { start: 0, end: 7 });
            assert!(press(edit, WM_KEYDOWN, VK_DELETE));
            assert_eq!(get_text(edit), " b");
            assert_eq!(undo(edit), text);

            // Digitar sobre uma seleção com o selo.
            highlight::style_needed(edit, length(edit) as isize);
            select(edit, Range { start: 1, end: 17 });
            assert!(press(edit, WM_CHAR, b'z' as u16));
            assert_eq!(get_text(edit), "azb");
            assert_eq!(undo(edit), text);

            // Só dentro do título: edição comum.
            highlight::style_needed(edit, length(edit) as isize);
            select(edit, Range { start: 6, end: 8 });
            assert!(!press(edit, WM_KEYDOWN, VK_DELETE));
            assert_eq!(get_text(edit), "a ![Fo](x.png) b");
            DestroyWindow(edit);
        }
    }

    /// O que entra no editor tem de sair idêntico.
    #[test]
    fn preserves_text() {
        unsafe {
            let edit = editor("");
            let big = "linha com acentuação e 😀\n".repeat(50_000);
            for text in [
                "", "\n", "a", "a\n", "a\n\n\nb\n", "\tação €\t", "{\\rtf1 {\\b negrito}}", "日本語 עברית",
                "a\u{b}b\u{c}c", "a\u{85}b", "\u{feff}a", "a\u{a0}\u{ad}\u{200d}b", "a\u{1}\u{7}\u{1a}\u{1b}b",
                "a\u{2028}b\u{2029}c", &big,
            ] {
                set_text(edit, text);
                assert!(get_text(edit) == text, "{:?}", text.chars().take(40).collect::<String>());
                assert!(!is_modified(edit));
                assert_eq!(send(edit, SCI_CANUNDO, 0, 0), 0);
            }
        }
    }

    #[test]
    fn caret_position_counts_characters_and_lines() {
        unsafe {
            let edit = editor("um\nação 😀x\ntrês");
            assert_eq!(line_count(edit), 3);
            for wrap in [false, true] {
                set_wrap(edit, wrap);
                select(edit, Range::caret(0));
                assert_eq!(caret_position(edit), (1, 1));
                assert!(Query { what: "x", flags: 0 }.select_next(edit, true));
                assert_eq!(caret_position(edit), (2, 7));
                go_to_line(edit, 3);
                assert_eq!(caret_position(edit), (3, 1));
            }
        }
    }

    #[test]
    fn typing_then_erasing_is_not_a_change() {
        unsafe {
            let edit = editor("");
            insert(edit, "abc");
            assert!(is_modified(edit));
            send(edit, SCI_SELECTALL, 0, 0);
            send(edit, SCI_CLEAR, 0, 0);
            assert!(!is_modified(edit), "apagar tudo volta ao texto salvo");

            set_text(edit, "abc");
            select(edit, Range { start: 2, end: 3 });
            insert(edit, "d");
            assert!(is_modified(edit), "mesmo tamanho, texto diferente");
            select(edit, Range { start: 2, end: 3 });
            insert(edit, "c");
            assert!(!is_modified(edit));
            DestroyWindow(edit);
        }
    }

    #[test]
    fn modified_state_follows_text_and_forced_changes() {
        unsafe {
            let edit = editor("abc");
            insert(edit, "x");
            assert!(is_modified(edit));
            set_style(edit, &Font::default(), 150, &EditorColors::default());
            assert_eq!(undo(edit), "abc");
            assert!(!is_modified(edit), "voltar ao texto salvo não é alteração");
            force_modified(edit);
            assert!(is_modified(edit));
            forget_history(edit);
            assert!(is_modified(edit));
            set_saved(edit);
            assert!(!is_modified(edit));
        }
    }

    #[test]
    fn find_wraps_in_both_directions() {
        unsafe {
            let edit = editor("Ação acao\nação");
            let query = Query { what: "ação", flags: 0 };
            let mut lines = Vec::new();
            for down in [true, true, true, false, false, false] {
                assert!(query.select_next(edit, down));
                lines.push(caret_position(edit));
            }
            assert_eq!(lines, [(1, 1), (2, 1), (1, 1), (2, 1), (1, 1), (2, 1)]);
            select(edit, Range::caret(0));
            assert!(Query { what: "ação", flags: SCFIND_MATCHCASE }.select_next(edit, true));
            assert_eq!(caret_position(edit), (2, 1));
            assert!(!Query { what: "aç", flags: SCFIND_WHOLEWORD }.select_next(edit, true));
        }
    }

    #[test]
    fn typing_a_search_extends_the_current_match() {
        unsafe {
            let edit = editor("ab abc abcd");
            for (what, expected) in [("a", 0), ("ab", 0), ("abc", 3), ("abcd", 7), ("ab", 7)] {
                assert!(Query { what, flags: 0 }.select_current(edit));
                assert_eq!(selection(edit).start, expected, "{what}");
            }
        }
    }

    #[test]
    fn replace_all_is_one_undo_step() {
        unsafe {
            let original = "a x\na\u{b}b A\n\na\n";
            for (with, expected) in [("aa", "aa x\naa\u{b}b aa\n\naa\n"), ("", " x\n\u{b}b \n\n\n"), ("é", "é x\né\u{b}b é\n\né\n")] {
                let edit = editor(original);
                assert_eq!(Query { what: "a", flags: 0 }.replace_all(edit, with), 4);
                assert_eq!(get_text(edit), expected);
                assert!(is_modified(edit));
                assert_eq!(undo(edit), original);
            }
        }
    }

    #[test]
    fn replace_selection_only_touches_matches() {
        unsafe {
            let edit = editor("um dois um");
            let query = Query { what: "um", flags: 0 };
            select(edit, Range { start: 3, end: 7 });
            query.replace_selection(edit, "X");
            assert_eq!(get_text(edit), "um dois um");
            select(edit, Range { start: 0, end: 2 });
            query.replace_selection(edit, "X");
            assert_eq!(get_text(edit), "X dois um");
            assert_eq!(selection(edit), Range::caret(1));
        }
    }

    /// Digita como o loop de mensagens do app faria.
    unsafe fn type_text(edit: HWND, text: &str) {
        for unit in text.encode_utf16() {
            let mut msg: MSG = zeroed();
            (msg.message, msg.wParam) = (WM_CHAR, unit as usize);
            if before_key(edit, &msg) {
                send(edit, WM_CHAR, unit as usize, 1);
            }
        }
    }

    unsafe fn undo_all(edit: HWND) -> Vec<String> {
        let mut steps = Vec::new();
        while send(edit, SCI_CANUNDO, 0, 0) != 0 {
            steps.push(undo(edit));
        }
        steps
    }

    #[test]
    fn typing_is_undone_word_by_word() {
        unsafe {
            let edit = editor("");
            type_text(edit, "um dois  três 😀 fim");
            assert_eq!(undo_all(edit), ["um dois  três 😀 ", "um dois  três ", "um dois  ", "um ", ""]);
            while send(edit, SCI_CANREDO, 0, 0) != 0 {
                send(edit, SCI_REDO, 0, 0);
            }
            assert_eq!(get_text(edit), "um dois  três 😀 fim");
        }
    }

    #[test]
    fn zoom_changes_the_line_height() {
        unsafe {
            const SCI_TEXTHEIGHT: u32 = 2279;
            let edit = editor("a");
            let heights = [50, 100, 120, 200].map(|zoom| {
                set_style(edit, &Font::default(), zoom, &EditorColors::default());
                send(edit, SCI_TEXTHEIGHT, 0, 0)
            });
            println!("alturas: {heights:?}");
            assert!(heights.is_sorted_by(|a, b| a < b), "{heights:?}");
        }
    }

    #[test]
    fn control_characters_are_not_typed() {
        unsafe {
            let edit = editor("");
            type_text(edit, "a\u{5}\u{b}\u{7f}b");
            assert_eq!(get_text(edit), "ab");
        }
    }

    #[test]
    fn undo_history_is_not_limited() {
        unsafe {
            let edit = editor("");
            for _ in 0..20_000 {
                insert(edit, "a\n");
            }
            let steps = (0..).take_while(|_| send(edit, SCI_CANUNDO, 0, 0) != 0 && send(edit, SCI_UNDO, 0, 0) == 0).count();
            assert_eq!(steps, 20_000);
        }
    }

    /// Salvar e recarregar do disco não podem apagar o que veio antes.
    #[test]
    fn undo_goes_past_saving_and_reloading() {
        unsafe {
            let edit = editor("início ");
            select(edit, Range::caret(length(edit) as isize));
            type_text(edit, "um dois");
            set_saved(edit);
            undo(edit);
            assert!(is_modified(edit), "desfazer depois de salvar é uma alteração");
            send(edit, SCI_REDO, 0, 0);
            reload_text(edit, "início um dois três");
            reload_text(edit, "outra coisa");
            assert!(!is_modified(edit));
            assert_eq!(undo_all(edit), ["início um dois três", "início um dois", "início um ", "início "]);
        }
    }

    #[test]
    fn reload_replaces_only_what_changed_and_can_be_undone() {
        unsafe {
            let edit = editor("linha 1\nlinha 2\n");
            assert_eq!(reload_text(edit, "linha 1\nlinha 2\nlinha 3\n"), 9);
            assert_eq!(reload_text(edit, "linha 1\nlinha 2\nlinha 3\n"), 0);
            for (old, new) in [
                ("a😀b", "a😁b"), ("😀", "🐀"), ("😀😀", "😀"), ("aa", "aaa"), ("é", "ê"), ("ã", "é"),
                ("a\nb", "a\n\nb"), ("a\n\n", "a\n"), ("antigo", ""), ("", "novo"),
            ] {
                let edit = editor(old);
                reload_text(edit, new);
                assert_eq!(get_text(edit), new);
                assert!(!is_modified(edit));
                assert_eq!(undo(edit), old);
                assert!(is_modified(edit));
            }
        }
    }

    #[test]
    fn common_ends_respect_characters() {
        let ends = |a: &str, b: &str| common_ends(a.as_bytes(), b.as_bytes());
        assert_eq!(ends("é", "ê"), (0, 0));
        assert_eq!(ends("xéy", "xêy"), (1, 1));
        assert_eq!(ends("a\r\n", "a\r\n\r\n"), (3, 0));
        assert_eq!(ends("ab", "ab"), (2, 0));
    }

    #[test]
    fn ctrl_d_adds_whole_words_from_the_cursor_and_any_match_from_a_selection() {
        unsafe {
            let edit = editor("casa casamento Casa casa casa");
            let count = || send(edit, SCI_GETSELECTIONS, 0, 0);
            add_next_match(edit);
            assert_eq!((selection(edit), count()), (Range { start: 0, end: 4 }, 1));
            add_next_match(edit);
            assert_eq!(count(), 2);
            type_text(edit, "lar");
            assert_eq!(get_text(edit), "lar casamento Casa lar casa");

            set_text(edit, "casa casamento Casa casa casa");
            select(edit, Range { start: 0, end: 4 });
            send(edit, SCI_SETSEL, 5, 9);
            add_next_match(edit);
            type_text(edit, "X");
            assert_eq!(get_text(edit), "casa Xmento Casa X casa");
        }
    }

    #[test]
    fn all_matches_and_single_cursor() {
        unsafe {
            let edit = editor("um dois um umbigo um");
            select_all_matches(edit);
            assert_eq!(send(edit, SCI_GETSELECTIONS, 0, 0), 3);
            assert!(has_many_cursors(edit));
            drop_last_cursor(edit);
            assert_eq!(send(edit, SCI_GETSELECTIONS, 0, 0), 2);
            single_cursor(edit);
            assert!(!has_many_cursors(edit));
            set_text(edit, "");
            select_all_matches(edit);
            assert!(!has_many_cursors(edit));
        }
    }

    #[test]
    fn cursors_are_added_in_a_column() {
        unsafe {
            let edit = editor("abc\nabc\na\nabc");
            select(edit, Range::caret(2));
            for _ in 0..5 {
                add_cursor(edit, true);
            }
            type_text(edit, "-");
            assert_eq!(get_text(edit), "ab-c\nab-c\na-\nab-c");
        }
    }

    #[test]
    fn line_commands() {
        unsafe {
            let run = |text: &str, sel: (isize, isize), command: &dyn Fn(HWND)| {
                let edit = editor(text);
                select(edit, Range { start: sel.0, end: sel.1 });
                command(edit);
                let result = get_text(edit);
                if send(edit, SCI_CANUNDO, 0, 0) != 0 {
                    assert_eq!(undo(edit), text, "um só desfazer");
                }
                result
            };
            let up = |e| move_lines(e, false);
            let down = |e| move_lines(e, true);
            assert_eq!(run("a\nb\nc", (7, 7), &up), "a\nc\nb");
            assert_eq!(run("a\nb\nc", (0, 4), &down), "c\na\nb");
            assert_eq!(run("a\nb\nc", (3, 3), &|e| duplicate_lines(e, true)), "a\nb\nb\nc");
            assert_eq!(run("a\nb\nc", (0, 3), &|e| duplicate_lines(e, false)), "a\na\nb\nc");
            assert_eq!(run("a\nb\nc", (3, 3), &|e| delete_lines(e)), "a\nc");
            assert_eq!(run("a\nb\nc", (3, 6), &|e| delete_lines(e)), "a\nc");
            assert_eq!(run("a\nb\nc", (6, 6), &|e| delete_lines(e)), "a\nb");
            assert_eq!(run("a", (0, 0), &|e| delete_lines(e)), "");
            assert_eq!(run("ab\nc", (1, 1), &|e| insert_line(e, true)), "ab\n\nc");
            assert_eq!(run("ab\nc", (1, 1), &|e| insert_line(e, false)), "\nab\nc");

            let edit = editor("a\nb\nc");
            select(edit, Range::caret(6));
            for expected in ["", "ACB", "CAB", "CAB"].iter().skip(1) {
                move_lines(edit, false);
                assert_eq!(get_text(edit).replace('\n', "").to_uppercase(), *expected);
                assert_eq!(selection(edit).start, selection(edit).end);
            }
            set_text(edit, "a\nb\nc");
            let selected: Vec<_> = (0..4).map(|_| { select_line(edit); selected_text(edit) }).collect();
            assert_eq!(selected, ["a\n", "a\nb\n", "a\nb\nc", "a\nb\nc"]);
        }
    }
}
