//! Impressão: nome do arquivo no topo e número da página no rodapé, como no Bloco de Notas.

use super::editor::{self, EditorColors, Font};
use super::{message, send, tabs, theme, wide, Ui, FONT};
use crate::scintilla::{RangeToFormat, SCI_FORMATRANGEFULL, SCI_SETPRINTWRAPMODE, SC_WRAP_WORD};
use std::cell::Cell;
use std::mem::{size_of, zeroed};
use std::ops::RangeInclusive;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
struct Setup {
    devmode: HGLOBAL,
    devnames: HGLOBAL,
    /// Centésimos de milímetro.
    margins: RECT,
}

thread_local! {
    static SETUP: Cell<Setup> = const { Cell::new(Setup {
        devmode: null_mut(),
        devnames: null_mut(),
        margins: RECT { left: 2000, top: 2500, right: 2000, bottom: 2500 },
    }) };
}

pub unsafe fn page_setup(ui: Ui) {
    let setup = SETUP.get();
    let mut dialog = PAGESETUPDLGW {
        lStructSize: size_of::<PAGESETUPDLGW>() as u32,
        hwndOwner: ui.main,
        hDevMode: setup.devmode,
        hDevNames: setup.devnames,
        Flags: PSD_MARGINS | PSD_INHUNDREDTHSOFMILLIMETERS,
        rtMargin: setup.margins,
        ..zeroed()
    };
    if theme::dark_dialogs(false, || PageSetupDlgW(&mut dialog)) != 0 {
        SETUP.set(Setup { devmode: dialog.hDevMode, devnames: dialog.hDevNames, margins: dialog.rtMargin });
    }
}

pub unsafe fn print(ui: Ui) {
    let setup = SETUP.get();
    let selected = editor::selected_text(ui.edit());
    let mut dialog: PRINTDLGW = zeroed();
    dialog.lStructSize = size_of::<PRINTDLGW>() as u32;
    dialog.hwndOwner = ui.main;
    dialog.hDevMode = setup.devmode;
    dialog.hDevNames = setup.devnames;
    dialog.Flags = PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE | if selected.is_empty() { PD_NOSELECTION } else { 0 };
    dialog.nFromPage = 1;
    dialog.nToPage = 1;
    dialog.nMinPage = 1;
    dialog.nMaxPage = u16::MAX;
    dialog.nCopies = 1;
    if theme::dark_dialogs(false, || PrintDlgW(&mut dialog)) == 0 {
        return;
    }
    SETUP.set(Setup { devmode: dialog.hDevMode, devnames: dialog.hDevNames, ..setup });
    let text = if dialog.Flags & PD_SELECTION != 0 { selected } else { editor::get_text(ui.edit()) };
    let pages = if dialog.Flags & PD_PAGENUMS != 0 {
        dialog.nFromPage as usize..=dialog.nToPage as usize
    } else {
        1..=usize::MAX
    };
    let dc = dialog.hDC;
    if !print_text(dc, &text, &FONT.get(), setup.margins, &tabs::with(|tab| tab.name()), None, pages) {
        message(ui.main, "Não foi possível imprimir.", MB_ICONERROR);
    }
    DeleteDC(dc);
}

/// Usa um segundo editor, invisível: assim o zoom e as cores do tema não afetam o papel.
unsafe fn print_text(
    dc: HDC,
    text: &str,
    font: &Font,
    margins: RECT,
    name: &str,
    output: Option<&str>,
    pages: RangeInclusive<usize>,
) -> bool {
    let name = wide(name);
    let output = output.map(wide);
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: name.as_ptr(),
        lpszOutput: output.as_ref().map_or(null(), |path| path.as_ptr()),
        ..zeroed()
    };
    if StartDocW(dc, &info) <= 0 {
        // Cancelar a escolha do arquivo (PDF, por exemplo) não é erro.
        return GetLastError() == ERROR_CANCELLED;
    }
    let edit = editor::create(null_mut(), WS_POPUP);
    let paper = EditorColors { background: 0xFFFFFF, ..EditorColors::default() };
    editor::set_style(edit, font, 100, &paper);
    send(edit, SCI_SETPRINTWRAPMODE, SC_WRAP_WORD, 0);
    editor::set_text(edit, text);

    // Tudo em pixels da impressora, relativo ao canto da área imprimível.
    let cap = |index: u32| GetDeviceCaps(dc, index as i32);
    let (dpi_x, dpi_y) = (cap(LOGPIXELSX), cap(LOGPIXELSY));
    let (left, top) = (cap(PHYSICALOFFSETX), cap(PHYSICALOFFSETY));
    let (width, height) = (cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT));
    let margin = |hundredths: i32, dpi: i32| hundredths * dpi / 2540;
    let body = RECT {
        left: (margin(margins.left, dpi_x) - left).max(0),
        top: (margin(margins.top, dpi_y) - top).max(0),
        right: width - margin(margins.right, dpi_x) - left,
        bottom: height - margin(margins.bottom, dpi_y) - top,
    };

    let log = LOGFONTW { lfHeight: -(font.decipoints * dpi_y / 720), lfWidth: 0, ..font.log };
    let header_font = CreateFontIndirectW(&log);
    let end = editor::length(edit) as isize;
    let mut position = 0;
    let mut ok = true;
    for page in 1..=*pages.end() {
        let render = pages.contains(&page);
        let mut range = RangeToFormat {
            hdc: dc,
            hdc_target: dc,
            rc: body,
            page: RECT { left: 0, top: 0, right: width, bottom: height },
            start: position,
            end,
        };
        if render {
            ok = StartPage(dc) > 0;
            if !ok {
                break;
            }
            let old = SelectObject(dc, header_font);
            let footer = wide(&format!("Página {page}"));
            for (text, y, align) in [(&name, body.top, TA_BOTTOM), (&footer, body.bottom, TA_TOP)] {
                SetTextAlign(dc, TA_CENTER | align);
                let gap = if align == TA_TOP { dpi_y / 6 } else { -dpi_y / 6 };
                TextOutW(dc, (body.left + body.right) / 2, y + gap, text.as_ptr(), text.len() as i32 - 1);
            }
            SetTextAlign(dc, TA_LEFT | TA_TOP);
            SelectObject(dc, old);
        }
        let next = send(edit, SCI_FORMATRANGEFULL, render as usize, &raw mut range as isize);
        if render {
            ok = EndPage(dc) > 0;
        }
        if !ok || next <= position || next >= end {
            break;
        }
        position = next;
    }
    DeleteObject(header_font);
    editor::forget(edit);
    DestroyWindow(edit);
    if ok {
        EndDoc(dc) > 0
    } else {
        AbortDoc(dc);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::core::w;

    /// Gera um PDF real: `PDF_TESTE=C:\saida.pdf cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn prints_to_pdf() {
        let output = std::env::var("PDF_TESTE").unwrap();
        unsafe {
            let dc = CreateDCW(w!("WINSPOOL"), w!("Microsoft Print to PDF"), null(), null());
            assert!(!dc.is_null());
            let text: String = (1..=120).map(|n| format!("Linha {n}\tação € 😀\n")).collect();
            let margins = SETUP.get().margins;
            assert!(print_text(dc, &text, &Font::default(), margins, "teste.txt", Some(&output), 2..=3));
            DeleteDC(dc);
        }
    }
}
