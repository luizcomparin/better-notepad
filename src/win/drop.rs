//! Arrastar arquivos para a janela. O editor já recebe textos arrastados, mas
//! trataria um arquivo como texto com o caminho dele; por isso ficamos na frente dele e só repassamos o que não é arquivo.
//! Imagens soltas sobre o editor viram selos no ponto onde caíram (`image`); os outros arquivos abrem em abas.

use super::image::{Dropped, WM_INSERT_IMAGES};
use super::send;
use super::session::WM_OPEN_PATH;
use crate::scintilla::SCI_POSITIONFROMPOINT;
use std::cell::Cell;
use std::ffi::{c_void, OsString};
use std::mem::{transmute, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::core::{w, GUID};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL};
use windows_sys::Win32::System::Ole::{
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_LINK,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

type Object = *mut c_void;
type HResult = i32;

/// IDropTarget, de oleidl.h.
#[repr(C)]
struct DropTargetVtbl {
    query_interface: unsafe extern "system" fn(Object, *const GUID, *mut Object) -> HResult,
    add_ref: unsafe extern "system" fn(Object) -> u32,
    release: unsafe extern "system" fn(Object) -> u32,
    drag_enter: unsafe extern "system" fn(Object, Object, u32, POINTL, *mut u32) -> HResult,
    drag_over: unsafe extern "system" fn(Object, u32, POINTL, *mut u32) -> HResult,
    drag_leave: unsafe extern "system" fn(Object) -> HResult,
    drop: unsafe extern "system" fn(Object, Object, u32, POINTL, *mut u32) -> HResult,
}

static VTABLE: DropTargetVtbl = DropTargetVtbl { query_interface, add_ref, release, drag_enter, drag_over, drag_leave, drop };

#[repr(C)]
struct Target {
    vtable: *const DropTargetVtbl,
    references: Cell<u32>,
    /// O receptor original do editor; pode ser nulo.
    inner: Object,
    main: HWND,
    /// A janela que recebe, e se ela é um editor que aceita imagens.
    window: HWND,
    images: bool,
    /// O que está sendo arrastado agora são arquivos.
    files: Cell<bool>,
}

/// Coloca nosso receptor na frente do que o editor registrou. `images`: imagens viram selos.
pub unsafe fn install(main: HWND, edit: HWND, images: bool) {
    // Propriedade em que o OLE guarda o receptor de cada janela.
    let inner = GetPropW(edit, w!("OleDropTargetInterface"));
    if !inner.is_null() {
        (vtable(inner).add_ref)(inner);
        RevokeDragDrop(edit);
    }
    let target = Target { vtable: &VTABLE, references: Cell::new(1), inner, main, window: edit, images, files: Cell::new(false) };
    let target: Object = Box::into_raw(Box::new(target)).cast();
    if RegisterDragDrop(edit, target) < 0 && !inner.is_null() {
        RegisterDragDrop(edit, inner);
    }
    release(target);
}

unsafe fn vtable<'a>(target: Object) -> &'a DropTargetVtbl {
    &**(target as *const *const DropTargetVtbl)
}

unsafe fn this<'a>(target: Object) -> &'a Target {
    &*(target as *const Target)
}

unsafe extern "system" fn query_interface(target: Object, iid: *const GUID, out: *mut Object) -> HResult {
    const IUNKNOWN: u128 = 0x00000000_0000_0000_C000_000000000046;
    const IDROPTARGET: u128 = 0x00000122_0000_0000_C000_000000000046;
    let same = |id: u128| {
        let (a, b) = (&*iid, GUID::from_u128(id));
        (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
    };
    if same(IUNKNOWN) || same(IDROPTARGET) {
        add_ref(target);
        *out = target;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(target: Object) -> u32 {
    let references = &this(target).references;
    references.set(references.get() + 1);
    references.get()
}

unsafe extern "system" fn release(target: Object) -> u32 {
    let left = this(target).references.get() - 1;
    this(target).references.set(left);
    if left == 0 {
        let inner = this(target).inner;
        drop_box(target);
        if !inner.is_null() {
            (vtable(inner).release)(inner);
        }
    }
    left
}

unsafe fn drop_box(target: Object) {
    std::mem::drop(Box::from_raw(target as *mut Target));
}

/// Com um diálogo aberto, abrir outra aba confundiria a operação em andamento.
unsafe fn file_effect(target: &Target, allowed: u32) -> u32 {
    if IsWindowEnabled(target.main) == 0 {
        0
    } else if allowed & DROPEFFECT_COPY != 0 {
        DROPEFFECT_COPY
    } else {
        allowed & DROPEFFECT_LINK
    }
}

unsafe extern "system" fn drag_enter(target: Object, data: Object, keys: u32, at: POINTL, effect: *mut u32) -> HResult {
    let this = this(target);
    this.files.set(has_files(data));
    if this.files.get() {
        *effect = file_effect(this, *effect);
        S_OK
    } else if this.inner.is_null() {
        *effect = 0;
        S_OK
    } else {
        (vtable(this.inner).drag_enter)(this.inner, data, keys, at, effect)
    }
}

unsafe extern "system" fn drag_over(target: Object, keys: u32, at: POINTL, effect: *mut u32) -> HResult {
    let this = this(target);
    if this.files.get() {
        *effect = file_effect(this, *effect);
        S_OK
    } else if this.inner.is_null() {
        *effect = 0;
        S_OK
    } else {
        (vtable(this.inner).drag_over)(this.inner, keys, at, effect)
    }
}

unsafe extern "system" fn drag_leave(target: Object) -> HResult {
    let this = this(target);
    if this.files.replace(false) || this.inner.is_null() {
        S_OK
    } else {
        (vtable(this.inner).drag_leave)(this.inner)
    }
}

unsafe extern "system" fn drop(target: Object, data: Object, keys: u32, at: POINTL, effect: *mut u32) -> HResult {
    let this = this(target);
    if this.files.replace(false) {
        *effect = file_effect(this, *effect);
        if *effect != 0 {
            let format = files_format();
            let mut medium: STGMEDIUM = zeroed();
            type GetData = unsafe extern "system" fn(Object, *const FORMATETC, *mut STGMEDIUM) -> HResult;
            let get_data: GetData = transmute(method(data, 3));
            if get_data(data, &format, &mut medium) == S_OK {
                let (images, others): (Vec<PathBuf>, Vec<PathBuf>) =
                    paths(medium.u.hGlobal).into_iter().partition(|path| this.images && crate::images::is_image(path));
                ReleaseStgMedium(&mut medium);
                if !images.is_empty() {
                    let mut point = POINT { x: at.x, y: at.y };
                    ScreenToClient(this.window, &mut point);
                    let position = send(this.window, SCI_POSITIONFROMPOINT, point.x as usize, point.y as isize);
                    let dropped = Dropped { edit: this.window, position, files: images };
                    PostMessageW(this.main, WM_INSERT_IMAGES, 0, Box::into_raw(Box::new(dropped)) as isize);
                }
                for path in others {
                    PostMessageW(this.main, WM_OPEN_PATH, 0, Box::into_raw(Box::new(path)) as isize);
                }
            }
        }
        S_OK
    } else if this.inner.is_null() {
        *effect = 0;
        S_OK
    } else {
        (vtable(this.inner).drop)(this.inner, data, keys, at, effect)
    }
}

unsafe fn method(object: Object, index: usize) -> *const c_void {
    *(*(object as *const *const *const c_void)).add(index)
}

fn files_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32,
    }
}

unsafe fn has_files(data: Object) -> bool {
    type QueryGetData = unsafe extern "system" fn(Object, *const FORMATETC) -> HResult;
    let query: QueryGetData = transmute(method(data, 5));
    query(data, &files_format()) == S_OK
}

/// Os arquivos de uma lista do Explorer (soltos ou copiados), sem as pastas.
pub unsafe fn paths(drop: HDROP) -> Vec<PathBuf> {
    if drop.is_null() {
        return Vec::new();
    }
    let mut paths = Vec::new();
    for index in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
        let mut buffer = vec![0u16; DragQueryFileW(drop, index, null_mut(), 0) as usize + 1];
        let len = DragQueryFileW(drop, index, buffer.as_mut_ptr(), buffer.len() as u32);
        let path = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
        if !path.is_dir() {
            paths.push(path);
        }
    }
    paths
}

/// Responde logo ao Explorer e abre depois, uma mensagem por arquivo.
unsafe fn open_files(main: HWND, drop: HDROP) {
    for path in paths(drop) {
        PostMessageW(main, WM_OPEN_PATH, 0, Box::into_raw(Box::new(path)) as isize);
    }
}

/// WM_DROPFILES: arquivos soltos nas barras, fora do editor.
pub unsafe fn dropped_on_window(main: HWND, wparam: WPARAM) {
    let drop = wparam as HDROP;
    if IsWindowEnabled(main) != 0 {
        open_files(main, drop);
    }
    DragFinish(drop);
}

#[cfg(test)]
mod tests {
    use super::super::{editor, wide};
    use super::*;
    use windows_sys::Win32::UI::Shell::{ILFindLastID, SHCreateDataObject, SHParseDisplayName};

    /// Simula o Explorer soltando `path` sobre um editor invisível e devolve a mensagem postada.
    unsafe fn drop_on_editor(path: &std::path::Path, images: bool) -> MSG {
        let edit = editor::create(null_mut(), WS_POPUP);
        assert!(!GetPropW(edit, w!("OleDropTargetInterface")).is_null(), "o editor não registrou receptor");
        install(edit, edit, images);
        let target = GetPropW(edit, w!("OleDropTargetInterface"));
        assert!(std::ptr::eq(vtable(target), &VTABLE));
        assert!(!this(target).inner.is_null());

        let parse = |path: &std::path::Path| {
            let mut item = null_mut();
            let name = wide(path.to_str().unwrap());
            assert!(SHParseDisplayName(name.as_ptr(), null_mut(), &mut item, 0, null_mut()) >= 0);
            item
        };
        let folder = parse(path.parent().unwrap());
        let item = ILFindLastID(parse(path));
        let mut data: Object = null_mut();
        let idataobject = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);
        let items = [item as *const _];
        assert!(SHCreateDataObject(folder, 1, items.as_ptr(), null_mut(), &idataobject, &mut data) >= 0);

        let at = POINTL { x: 0, y: 0 };
        let mut effect = DROPEFFECT_COPY;
        (vtable(target).drag_enter)(target, data, 0, at, &mut effect);
        assert_eq!(effect, DROPEFFECT_COPY);
        (vtable(target).drop)(target, data, 0, at, &mut effect);

        let mut msg: MSG = zeroed();
        assert_ne!(PeekMessageW(&mut msg, edit, 0, 0, PM_REMOVE), 0, "nada foi postado");
        DestroyWindow(edit);
        msg
    }

    #[test]
    fn dropped_file_is_opened() {
        unsafe {
            let path = std::env::current_exe().unwrap();
            let msg = drop_on_editor(&path, true);
            assert_eq!(msg.message, WM_OPEN_PATH);
            assert_eq!(*Box::from_raw(msg.lParam as *mut PathBuf), path);
        }
    }

    #[test]
    fn dropped_image_becomes_a_badge_only_in_editors() {
        unsafe {
            // Ao lado do .exe de teste, e não na pasta temporária: ela pode vir no formato curto
            // (RUNNER~1, no GitHub Actions), e o Windows entrega o arquivo solto com o caminho longo.
            let dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
            let path = dir.join(format!("better-notepad-solta-{}.png", std::process::id()));
            std::fs::write(&path, b"x").unwrap();
            let msg = drop_on_editor(&path, true);
            assert_eq!(msg.message, WM_INSERT_IMAGES);
            let dropped = Box::from_raw(msg.lParam as *mut Dropped);
            assert_eq!(dropped.files, std::slice::from_ref(&path));
            assert_eq!(dropped.position, 0);
            // Na visão formatada, uma imagem é um arquivo como outro qualquer.
            assert_eq!(drop_on_editor(&path, false).message, WM_OPEN_PATH);
            std::fs::remove_file(&path).unwrap();
        }
    }
}
