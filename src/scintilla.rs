//! O trecho de `third_party/scintilla/include/Scintilla.h` que usamos.

use std::ffi::c_void;
use std::mem::size_of;
use windows_sys::Win32::Foundation::{HINSTANCE, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::NMHDR;

unsafe extern "C" {
    /// Registra a classe de janela "Scintilla".
    pub fn Scintilla_RegisterClasses(instance: HINSTANCE) -> i32;
}

// Documento
pub const SCI_CLEARALL: u32 = 2004;
pub const SCI_GETLENGTH: u32 = 2006;
pub const SCI_GETLINECOUNT: u32 = 2154;
pub const SCI_APPENDTEXT: u32 = 2282;
pub const SCI_GETRANGEPOINTER: u32 = 2643;
pub const SCI_DELETERANGE: u32 = 2645;
pub const SCI_SETCODEPAGE: u32 = 2037;
pub const SCI_SETMODEVENTMASK: u32 = 2359;
pub const SCI_GETMODEVENTMASK: u32 = 2378;
pub const SCI_SETCOMMANDEVENTS: u32 = 2717;

// Desfazer e estado de alteração
pub const SCI_REDO: u32 = 2011;
pub const SCI_SETUNDOCOLLECTION: u32 = 2012;
pub const SCI_SETSAVEPOINT: u32 = 2014;
pub const SCI_CANREDO: u32 = 2016;
pub const SCI_BEGINUNDOACTION: u32 = 2078;
pub const SCI_ENDUNDOACTION: u32 = 2079;
pub const SCI_GETMODIFY: u32 = 2159;
pub const SCI_CANUNDO: u32 = 2174;
pub const SCI_EMPTYUNDOBUFFER: u32 = 2175;
pub const SCI_UNDO: u32 = 2176;

// Edição
pub const SCI_INSERTTEXT: u32 = 2003;
pub const SCI_SELECTALL: u32 = 2013;
pub const SCI_REPLACESEL: u32 = 2170;
pub const SCI_CANPASTE: u32 = 2173;
pub const SCI_PASTE: u32 = 2179;
pub const SCI_CLEAR: u32 = 2180;
pub const SCI_LINEEND: u32 = 2314;
pub const SCI_NEWLINE: u32 = 2329;
pub const SCI_COPYALLOWLINE: u32 = 2519;
pub const SCI_MOVESELECTEDLINESUP: u32 = 2620;
pub const SCI_MOVESELECTEDLINESDOWN: u32 = 2621;
pub const SCI_CUTALLOWLINE: u32 = 2810;

// Posições e seleção
pub const SCI_GETCURRENTPOS: u32 = 2008;
pub const SCI_GETANCHOR: u32 = 2009;
pub const SCI_GETCOLUMN: u32 = 2129;
pub const SCI_GETLINEENDPOSITION: u32 = 2136;
pub const SCI_GETSELECTIONSTART: u32 = 2143;
pub const SCI_GETSELECTIONEND: u32 = 2145;
pub const SCI_SETSEL: u32 = 2160;
pub const SCI_LINEFROMPOSITION: u32 = 2166;
pub const SCI_POSITIONFROMLINE: u32 = 2167;
pub const SCI_SCROLLCARET: u32 = 2169;
pub const SCI_SELECTIONISRECTANGLE: u32 = 2372;
pub const SCI_FINDCOLUMN: u32 = 2456;
pub const SCI_SETMULTIPLESELECTION: u32 = 2563;
pub const SCI_SETADDITIONALSELECTIONTYPING: u32 = 2565;
pub const SCI_GETSELECTIONS: u32 = 2570;
pub const SCI_SETSELECTION: u32 = 2572;
pub const SCI_ADDSELECTION: u32 = 2573;
pub const SCI_GETSELECTIONNCARET: u32 = 2577;
pub const SCI_GETSELECTIONNANCHOR: u32 = 2579;
pub const SCI_SETSELECTIONNCARET: u32 = 2576;
pub const SCI_SETSELECTIONNANCHOR: u32 = 2578;
pub const SCI_POSITIONFROMPOINT: u32 = 2022;
pub const SCI_POINTYFROMPOSITION: u32 = 2165;
pub const SCI_POINTXFROMPOSITION: u32 = 2164;
pub const SCI_TEXTHEIGHT: u32 = 2279;
pub const SCI_SETMOUSEDWELLTIME: u32 = 2264;
pub const SCI_SETVIRTUALSPACEOPTIONS: u32 = 2596;
pub const SCI_SETRECTANGULARSELECTIONMODIFIER: u32 = 2598;
pub const SCI_SETMULTIPASTE: u32 = 2614;
pub const SCI_COUNTCHARACTERS: u32 = 2633;
pub const SCI_DROPSELECTIONN: u32 = 2671;
pub const SCI_MULTIPLESELECTADDNEXT: u32 = 2688;
pub const SCI_MULTIPLESELECTADDEACH: u32 = 2689;

// Busca
pub const SCI_GETTARGETEND: u32 = 2193;
pub const SCI_REPLACETARGET: u32 = 2194;
pub const SCI_SEARCHINTARGET: u32 = 2197;
pub const SCI_SETSEARCHFLAGS: u32 = 2198;
pub const SCI_SETTARGETRANGE: u32 = 2686;
pub const SCI_TARGETWHOLEDOCUMENT: u32 = 2690;

// Estilos, para pintar o texto nós mesmos
pub const SCI_CLEARDOCUMENTSTYLE: u32 = 2005;
pub const SCI_GETENDSTYLED: u32 = 2028;
pub const SCI_STARTSTYLING: u32 = 2032;
pub const SCI_SETSTYLINGEX: u32 = 2073;
pub const SCI_SETLINESTATE: u32 = 2092;
pub const SCI_GETLINESTATE: u32 = 2093;
pub const SCI_STYLESETBOLD: u32 = 2053;
pub const SCI_STYLESETEOLFILLED: u32 = 2057;
pub const SCI_STYLESETUNDERLINE: u32 = 2059;
pub const SCI_DOCLINEFROMVISIBLE: u32 = 2221;
pub const SCI_VISIBLEFROMDOCLINE: u32 = 2220;
pub const SCI_LINESONSCREEN: u32 = 2370;
pub const SCI_GETCHARACTERPOINTER: u32 = 2520;
pub const SCI_GETSTYLEAT: u32 = 2010;
pub const SCI_STYLEGETSIZEFRACTIONAL: u32 = 2062;
pub const SCI_STYLESETVISIBLE: u32 = 2074;
pub const SCI_STYLESETINVISIBLEREPRESENTATION: u32 = 2256;
pub const SCI_STYLESETHOTSPOT: u32 = 2409;

// Aparência
pub const SCI_STYLECLEARALL: u32 = 2050;
pub const SCI_STYLESETFORE: u32 = 2051;
pub const SCI_STYLESETBACK: u32 = 2052;
pub const SCI_STYLESETITALIC: u32 = 2054;
pub const SCI_STYLESETFONT: u32 = 2056;
pub const SCI_STYLESETSIZEFRACTIONAL: u32 = 2061;
pub const SCI_STYLESETWEIGHT: u32 = 2063;
pub const SCI_STYLESETCHARACTERSET: u32 = 2066;
pub const SCI_GETFIRSTVISIBLELINE: u32 = 2152;
pub const SCI_SETMARGINLEFT: u32 = 2155;
pub const SCI_SETMARGINRIGHT: u32 = 2157;
pub const SCI_SETMARGINTYPEN: u32 = 2240;
pub const SCI_SETMARGINWIDTHN: u32 = 2242;
pub const SCI_GETMARGINWIDTHN: u32 = 2243;
pub const SC_MARGIN_NUMBER: isize = 1;
pub const SCI_TEXTWIDTH: u32 = 2276;
pub const SCI_SETWRAPMODE: u32 = 2268;
pub const SCI_SETSCROLLWIDTH: u32 = 2274;
pub const SCI_ASSIGNCMDKEY: u32 = 2070;
pub const SCI_USEPOPUP: u32 = 2371;
pub const SCI_SETPRINTWRAPMODE: u32 = 2406;
pub const SCI_SETSCROLLWIDTHTRACKING: u32 = 2516;
pub const SCI_SETFIRSTVISIBLELINE: u32 = 2613;
pub const SCI_SETELEMENTCOLOUR: u32 = 2753;
pub const SCI_FORMATRANGEFULL: u32 = 2777;

pub const SC_CP_UTF8: usize = 65001;
pub const SC_MOD_INSERTTEXT: usize = 1;
pub const SC_MOD_DELETETEXT: usize = 2;
pub const SC_MULTIPASTE_EACH: usize = 1;
pub const SC_WRAP_WORD: usize = 1;
pub const SCFIND_WHOLEWORD: u32 = 2;
pub const SCFIND_MATCHCASE: u32 = 4;
pub const SCMOD_CTRL: usize = 2;
pub const SCMOD_ALT: usize = 4;
pub const SCVS_RECTANGULARSELECTION: usize = 1;
pub const STYLE_DEFAULT: usize = 32;
pub const STYLE_LINENUMBER: usize = 33;
pub const SC_ELEMENT_SELECTION_TEXT: usize = 10;
pub const SC_ELEMENT_SELECTION_BACK: usize = 11;
pub const SC_ELEMENT_SELECTION_ADDITIONAL_TEXT: usize = 12;
pub const SC_ELEMENT_SELECTION_ADDITIONAL_BACK: usize = 13;
pub const SC_ELEMENT_SELECTION_INACTIVE_TEXT: usize = 16;
pub const SC_ELEMENT_SELECTION_INACTIVE_BACK: usize = 17;
pub const SC_ELEMENT_CARET: usize = 40;
pub const SC_ELEMENT_CARET_ADDITIONAL: usize = 41;

// Avisos, recebidos por WM_NOTIFY
pub const SCN_UPDATEUI: u32 = 2007;
pub const SCN_MODIFIED: u32 = 2008;
pub const SCN_STYLENEEDED: u32 = 2000;
pub const SCN_DWELLSTART: u32 = 2016;
pub const SCN_DWELLEND: u32 = 2017;
pub const SCN_HOTSPOTRELEASECLICK: u32 = 2027;

/// SCNotification, até os campos que usamos.
#[repr(C)]
pub struct Notification {
    pub header: NMHDR,
    pub position: isize,
    pub ch: i32,
    pub modifiers: i32,
    pub modification_type: i32,
    pub text: *const u8,
    pub length: isize,
    pub lines_added: isize,
    pub message: i32,
    pub wparam: usize,
    pub lparam: isize,
    pub line: isize,
    pub fold_level_now: i32,
    pub fold_level_prev: i32,
    pub margin: i32,
    pub list_type: i32,
    /// Ponto do mouse em SCN_DWELLSTART, na área do editor.
    pub x: i32,
    pub y: i32,
}

/// Sci_RangeToFormatFull.
#[repr(C)]
pub struct RangeToFormat {
    pub hdc: HDC,
    pub hdc_target: HDC,
    /// Em pixels do dispositivo.
    pub rc: RECT,
    pub page: RECT,
    pub start: isize,
    pub end: isize,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<RangeToFormat>() == 64);
    assert!(size_of::<NMHDR>() == 24);
    assert!(size_of::<*mut c_void>() == 8);
};
