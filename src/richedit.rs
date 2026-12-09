//! O trecho de richedit.h que usamos; o windows-sys não o inclui.
//! O cabeçalho usa alinhamento de 4 bytes, daí os `packed(4)`.

use std::mem::size_of;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_USER;

pub const EM_CANPASTE: u32 = WM_USER + 50;
pub const EM_EXGETSEL: u32 = WM_USER + 52;
pub const EM_EXLIMITTEXT: u32 = WM_USER + 53;
pub const EM_EXLINEFROMCHAR: u32 = WM_USER + 54;
pub const EM_EXSETSEL: u32 = WM_USER + 55;
pub const EM_FORMATRANGE: u32 = WM_USER + 57;
pub const EM_GETOLEINTERFACE: u32 = WM_USER + 60;
pub const EM_SETBKGNDCOLOR: u32 = WM_USER + 67;
pub const EM_SETCHARFORMAT: u32 = WM_USER + 68;
pub const EM_SETEVENTMASK: u32 = WM_USER + 69;
pub const EM_SETTARGETDEVICE: u32 = WM_USER + 72;
pub const EM_STREAMIN: u32 = WM_USER + 73;
pub const EM_GETTEXTRANGE: u32 = WM_USER + 75;
pub const EM_SETUNDOLIMIT: u32 = WM_USER + 82;
pub const EM_REDO: u32 = WM_USER + 84;
pub const EM_CANREDO: u32 = WM_USER + 85;
pub const EM_STOPGROUPTYPING: u32 = WM_USER + 88;
pub const EM_SETTEXTMODE: u32 = WM_USER + 89;
pub const EM_GETTEXTEX: u32 = WM_USER + 94;
pub const EM_GETTEXTLENGTHEX: u32 = WM_USER + 95;
pub const EM_FINDTEXTEXW: u32 = WM_USER + 124;
pub const EM_GETSCROLLPOS: u32 = WM_USER + 221;
pub const EM_SETSCROLLPOS: u32 = WM_USER + 222;
pub const EM_SETZOOM: u32 = WM_USER + 225;

pub const EN_SELCHANGE: u32 = 0x0702;
pub const ENM_CHANGE: u32 = 0x0000_0001;
pub const ENM_SELCHANGE: u32 = 0x0008_0000;
pub const TM_PLAINTEXT: u32 = 1;
pub const TM_MULTILEVELUNDO: u32 = 8;
pub const TM_MULTICODEPAGE: u32 = 32;
pub const SF_TEXT: u32 = 0x01;
pub const SF_UNICODE: u32 = 0x10;
pub const SFF_SELECTION: u32 = 0x8000;
pub const FR_DOWN: u32 = 1;
#[cfg(test)]
pub const FR_WHOLEWORD: u32 = 2;
#[cfg(test)]
pub const FR_MATCHCASE: u32 = 4;
pub const SCF_ALL: u32 = 4;
pub const CFM_BOLD: u32 = 1;
pub const CFM_ITALIC: u32 = 2;
pub const CFM_CHARSET: u32 = 0x0800_0000;
pub const CFM_COLOR: u32 = 0x4000_0000;
pub const CFE_BOLD: u32 = 1;
pub const CFE_ITALIC: u32 = 2;
pub const CFM_FACE: u32 = 0x2000_0000;
pub const CFM_SIZE: u32 = 0x8000_0000;
pub const GTL_PRECISE: u32 = 2;
pub const GTL_NUMCHARS: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct CHARRANGE {
    pub cpMin: i32,
    pub cpMax: i32,
}

#[repr(C, packed(4))]
pub struct TEXTRANGEW {
    pub chrg: CHARRANGE,
    pub lpstrText: *mut u16,
}

#[repr(C, packed(4))]
pub struct FINDTEXTEXW {
    pub chrg: CHARRANGE,
    pub lpstrText: *const u16,
    pub chrgText: CHARRANGE,
}

#[repr(C)]
pub struct FORMATRANGE {
    pub hdc: HDC,
    pub hdcTarget: HDC,
    pub rc: RECT,
    pub rcPage: RECT,
    pub chrg: CHARRANGE,
}

#[repr(C, packed(4))]
pub struct EDITSTREAM {
    pub dwCookie: usize,
    pub dwError: u32,
    pub pfnCallback: Option<unsafe extern "system" fn(usize, *mut u8, i32, *mut i32) -> u32>,
}

#[repr(C, packed(4))]
pub struct GETTEXTEX {
    pub cb: u32,
    pub flags: u32,
    pub codepage: u32,
    pub lpDefaultChar: *const u8,
    pub lpUsedDefChar: *mut i32,
}

#[repr(C)]
pub struct GETTEXTLENGTHEX {
    pub flags: u32,
    pub codepage: u32,
}

#[repr(C)]
pub struct CHARFORMATW {
    pub cbSize: u32,
    pub dwMask: u32,
    pub dwEffects: u32,
    pub yHeight: i32,
    pub yOffset: i32,
    pub crTextColor: u32,
    pub bCharSet: u8,
    pub bPitchAndFamily: u8,
    pub szFaceName: [u16; 32],
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<TEXTRANGEW>() == 16);
    assert!(size_of::<FINDTEXTEXW>() == 24);
    assert!(size_of::<FORMATRANGE>() == 56);
    assert!(size_of::<EDITSTREAM>() == 20);
    assert!(size_of::<GETTEXTEX>() == 28);
    assert!(size_of::<CHARFORMATW>() == 92);
};
