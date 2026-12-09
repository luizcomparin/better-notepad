//! Imagens pelo GDI+ do Windows: ler (PNG, JPEG, GIF, BMP, TIFF, ICO), desenhar reduzida e
//! gravar PNG. A gdiplus.dll só é carregada quando alguém mexe numa imagem.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{GlobalFree, RECT};
use windows_sys::Win32::Graphics::Gdi::{HBITMAP, HDC};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHBITMAP, GdipCreateBitmapFromStream, GdipCreateFromHDC, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawImageRectI, GdipGetImageHeight, GdipGetImageWidth, GdipGetPropertyItem, GdipGetPropertyItemSize,
    GdipImageRotateFlip, GdipSaveImageToFile, GdipSetInterpolationMode, GdipSetPixelOffsetMode, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, InterpolationModeHighQualityBicubic, PixelOffsetModeHighQuality, PropertyItem,
    Rotate180FlipNone, Rotate180FlipX, Rotate270FlipNone, Rotate270FlipX, Rotate90FlipNone, Rotate90FlipX,
    RotateNoneFlipX, Status,
};
use windows_sys::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// Codificador de PNG do GDI+.
const PNG: GUID = GUID::from_u128(0x557CF406_1A04_11D3_9A73_0000F81EF32E);
/// Sucesso, nas funções do GDI+.
const DONE: Status = 0;
/// Etiqueta EXIF da orientação, gravada pelas câmeras de celular.
const ORIENTATION: u32 = 0x0112;

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

fn start() -> Result<(), String> {
    if !STARTED.get() {
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let mut token = 0;
        if unsafe { GdiplusStartup(&mut token, &input, null_mut()) } != DONE {
            return Err("O GDI+ do Windows não pôde ser iniciado.".into());
        }
        STARTED.set(true);
    }
    Ok(())
}

pub struct Picture {
    bitmap: *mut GpBitmap,
    /// O GDI+ lê do fluxo enquanto a imagem existir.
    stream: *mut c_void,
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.bitmap.cast());
            if !self.stream.is_null() {
                // IUnknown::Release.
                let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*(*(self.stream as *const *const *const c_void)).add(2));
                release(self.stream);
            }
        }
    }
}

impl Picture {
    pub fn open(path: &Path) -> Result<Picture, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        Picture::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Picture, String> {
        start()?;
        let unknown = || "Formato de imagem não reconhecido.".to_owned();
        unsafe {
            let global = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            if global.is_null() {
                return Err("Sem memória para abrir a imagem.".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(global).cast(), bytes.len());
            GlobalUnlock(global);
            let mut stream = null_mut();
            if CreateStreamOnHGlobal(global, 1, &mut stream) < 0 {
                GlobalFree(global);
                return Err(unknown());
            }
            let mut bitmap = null_mut();
            let status = GdipCreateBitmapFromStream(stream, &mut bitmap);
            let picture = Picture { bitmap, stream };
            if status != DONE || bitmap.is_null() {
                return Err(unknown());
            }
            picture.orient();
            Ok(picture)
        }
    }

    /// Cópia de um bitmap do Windows (o que um print deixa na área de transferência).
    pub unsafe fn from_hbitmap(hbitmap: HBITMAP) -> Result<Picture, String> {
        start()?;
        let mut bitmap = null_mut();
        if GdipCreateBitmapFromHBITMAP(hbitmap, null_mut(), &mut bitmap) != DONE || bitmap.is_null() {
            return Err("A imagem copiada não pôde ser lida.".into());
        }
        Ok(Picture { bitmap, stream: null_mut() })
    }

    /// Gira como a câmera indicou.
    unsafe fn orient(&self) {
        let image = self.bitmap.cast();
        let mut size = 0;
        if GdipGetPropertyItemSize(image, ORIENTATION, &mut size) != DONE || (size as usize) < size_of::<PropertyItem>() {
            return;
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let item = buffer.as_mut_ptr() as *mut PropertyItem;
        if GdipGetPropertyItem(image, ORIENTATION, size, item) != DONE || (*item).value.is_null() || (*item).length < 2 {
            return;
        }
        let turn = match *((*item).value as *const u16) {
            2 => RotateNoneFlipX,
            3 => Rotate180FlipNone,
            4 => Rotate180FlipX,
            5 => Rotate90FlipX,
            6 => Rotate90FlipNone,
            7 => Rotate270FlipX,
            8 => Rotate270FlipNone,
            _ => return,
        };
        GdipImageRotateFlip(image, turn);
    }

    /// Largura e altura em pixels.
    pub fn size(&self) -> (i32, i32) {
        let (mut width, mut height) = (0, 0);
        unsafe {
            GdipGetImageWidth(self.bitmap.cast(), &mut width);
            GdipGetImageHeight(self.bitmap.cast(), &mut height);
        }
        (width as i32, height as i32)
    }

    /// Desenha em `rect`, suavizando a redução.
    pub unsafe fn draw(&self, dc: HDC, rect: RECT) {
        let mut graphics = null_mut();
        if GdipCreateFromHDC(dc, &mut graphics) != DONE {
            return;
        }
        GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
        GdipDrawImageRectI(graphics, self.bitmap.cast(), rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top);
        GdipDeleteGraphics(graphics);
    }

    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let name: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        match unsafe { GdipSaveImageToFile(self.bitmap.cast(), name.as_ptr(), &PNG, null()) } {
            DONE => Ok(()),
            _ => Err(format!("Não foi possível gravar {}.", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};

    #[test]
    fn reads_and_writes_png() {
        unsafe {
            let pixels = [0xFF0000u32, 0x00FF00, 0x0000FF, 0xFFFFFF, 0, 0];
            let hbitmap = CreateBitmap(3, 2, 1, 32, pixels.as_ptr().cast());
            let picture = Picture::from_hbitmap(hbitmap).unwrap();
            DeleteObject(hbitmap);
            assert_eq!(picture.size(), (3, 2));
            let path = std::env::temp_dir().join(format!("better-notepad-teste-{}.png", std::process::id()));
            picture.save_png(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(b"\x89PNG"));
            assert_eq!(Picture::open(&path).unwrap().size(), (3, 2));
            std::fs::remove_file(&path).unwrap();
            assert!(Picture::from_bytes(b"isto nao e imagem").is_err());
        }
    }
}
