//! Imagens no texto. Arrastar, colar ou inserir uma imagem copia o arquivo para a pasta `imagens`,
//! ao lado do arquivo da aba, e escreve `![título](imagens/nome.png)` no cursor; o editor mostra
//! isso como um selo (`highlight`, `editor`). Abas sem arquivo guardam as imagens na pasta do app,
//! e salvar as traz para junto do arquivo.

use super::picture::Picture;
use super::{drop, editor, message, session, tabs, viewer, Ui};
use crate::images;
use std::io;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_BITMAP, CF_HDROP, CF_UNICODETEXT};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_INSERT, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Pasta das imagens, ao lado do arquivo.
const FOLDER: &str = "imagens";
/// Imagens soltas sobre um editor; `lParam` é um `Box<Dropped>`.
pub const WM_INSERT_IMAGES: u32 = WM_APP + 2;
/// Clique num selo; `wParam` é o editor e `lParam`, a posição.
pub const WM_SHOW_IMAGE: u32 = WM_APP + 3;

pub struct Dropped {
    pub edit: HWND,
    pub position: isize,
    pub files: Vec<PathBuf>,
}

/// Pasta de imagens da aba ativa e a base dos caminhos relativos. Sem arquivo, a pasta é a do app
/// e os caminhos são absolutos.
fn folder() -> Option<(PathBuf, Option<PathBuf>)> {
    match tabs::with(|tab| tab.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from)) {
        Some(base) => Some((base.join(FOLDER), Some(base))),
        None => session::data_dir().map(|dir| (dir.join(FOLDER), None)),
    }
}

/// O caminho como fica escrito: relativo à pasta do arquivo, se der.
fn written(path: &Path, base: Option<&Path>) -> String {
    let relative = base.and_then(|base| path.strip_prefix(base).ok());
    relative.unwrap_or(path).to_string_lossy().into_owned()
}

/// O arquivo de um selo da aba ativa.
pub fn resolve(target: &str) -> PathBuf {
    let path = PathBuf::from(images::path_of(target));
    if path.is_absolute() {
        return path;
    }
    match tabs::with(|tab| tab.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from)) {
        Some(base) => base.join(path),
        None => path,
    }
}

/// Um nome livre em `dir` a partir de `name`: "foto.png", "foto (2).png"... Um arquivo que já
/// tem exatamente `data` também serve, para a mesma imagem não ser copiada duas vezes.
fn free_name(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let name = Path::new(name);
    let stem = name.file_stem().map_or_else(|| "imagem".into(), |s| s.to_string_lossy());
    let extension = name.extension().map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    (1..)
        .map(|n| if n == 1 { dir.join(format!("{stem}{extension}")) } else { dir.join(format!("{stem} ({n}){extension}")) })
        .find(|candidate| !candidate.exists() || std::fs::read(candidate).is_ok_and(|old| old == data))
        .unwrap_or_default()
}

/// Grava `data` em `dir` com um nome livre e devolve o caminho.
fn store(dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = free_name(dir, name, data);
    if !path.exists() {
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?.write_all(data)?;
    }
    Ok(path)
}

/// Copia para `dir`, a não ser que já esteja lá.
fn copy_into(dir: &Path, source: &Path) -> io::Result<PathBuf> {
    if source.parent().is_some_and(|parent| same_path(parent, dir)) {
        return Ok(source.to_path_buf());
    }
    let name = source.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
    store(dir, &name, &std::fs::read(source)?)
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Copia as imagens e escreve um selo para cada uma em `position` (ou no lugar da seleção).
pub unsafe fn insert_files(ui: Ui, edit: HWND, position: Option<isize>, files: &[PathBuf]) {
    let Some((dir, base)) = folder() else {
        return;
    };
    let mut badges = Vec::new();
    let mut failed = Vec::new();
    for file in files {
        match copy_into(&dir, file) {
            Ok(copy) => {
                let title = file.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                badges.push(images::markup(&title, &written(&copy, base.as_deref())));
            }
            Err(e) => failed.push(format!("{}: {e}", file.display())),
        }
    }
    insert(edit, position, &badges.join(" "));
    if !failed.is_empty() {
        message(ui.main, &format!("Não foi possível copiar para {}:\n\n{}", dir.display(), failed.join("\n")), MB_ICONWARNING);
    }
}

unsafe fn insert(edit: HWND, position: Option<isize>, text: &str) {
    if text.is_empty() {
        return;
    }
    match position {
        Some(position) => editor::insert_at(edit, position, text),
        None => editor::insert(edit, text),
    }
}

/// Editar > Inserir imagem: escolhe o arquivo.
pub unsafe fn choose(ui: Ui) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: ui.main,
        lpstrFilter: w!("Imagens\0*.png;*.jpg;*.jpeg;*.jfif;*.gif;*.bmp;*.tif;*.tiff;*.ico;*.webp\0Todos os arquivos (*.*)\0*.*\0"),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: w!("Inserir imagem"),
        Flags: OFN_EXPLORER | OFN_HIDEREADONLY | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST,
        ..zeroed()
    };
    if GetOpenFileNameW(&mut dialog) == 0 {
        return None;
    }
    let len = buffer.iter().position(|&u| u == 0)?;
    Some(std::ffi::OsString::from_wide(&buffer[..len]).into())
}

/// Ctrl+V ou Shift+Insert no editor. Devolve `true` se colou uma imagem.
pub unsafe fn key(ui: Ui, msg: &MSG) -> bool {
    let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
    let key = msg.wParam as u16;
    msg.message == WM_KEYDOWN
        && ((key == b'V' as u16 && down(VK_CONTROL) && !down(VK_SHIFT)) || (key == VK_INSERT && down(VK_SHIFT)))
        && paste(ui)
}

/// A área de transferência tem uma imagem para colar.
pub unsafe fn can_paste() -> bool {
    IsClipboardFormatAvailable(CF_UNICODETEXT as u32) == 0
        && [png_format(), CF_BITMAP as u32, CF_HDROP as u32].iter().any(|&f| IsClipboardFormatAvailable(f) != 0)
}

fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

enum Clip {
    Png(Vec<u8>),
    Bitmap(Result<Picture, String>),
    Files(Vec<PathBuf>),
}

/// Cola uma imagem: um print ou imagem copiada vira um PNG na pasta de imagens; arquivos de imagem
/// copiados no Explorer são copiados. Com texto na área de transferência, cola o texto (devolve
/// `false`), porque programas como o Word põem as duas coisas.
pub unsafe fn paste(ui: Ui) -> bool {
    if !can_paste() || OpenClipboard(ui.main) == 0 {
        return false;
    }
    let clip = if IsClipboardFormatAvailable(png_format()) != 0 {
        Clip::Png(global_bytes(GetClipboardData(png_format())))
    } else if IsClipboardFormatAvailable(CF_BITMAP as u32) != 0 {
        Clip::Bitmap(Picture::from_hbitmap(GetClipboardData(CF_BITMAP as u32)))
    } else {
        Clip::Files(drop::paths(GetClipboardData(CF_HDROP as u32)))
    };
    CloseClipboard();
    let edit = ui.edit();
    let Some((dir, base)) = folder() else {
        return false;
    };
    let name = pasted_name();
    let stored = match clip {
        Clip::Files(files) => {
            let files: Vec<PathBuf> = files.into_iter().filter(|f| images::is_image(f)).collect();
            if files.is_empty() {
                return false;
            }
            insert_files(ui, edit, None, &files);
            return true;
        }
        Clip::Png(bytes) if !bytes.is_empty() => store(&dir, &name, &bytes).map_err(|e| e.to_string()),
        Clip::Png(_) => Err("A imagem copiada está vazia.".into()),
        Clip::Bitmap(picture) => picture.and_then(|picture| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = free_name(&dir, &name, &[]);
            picture.save_png(&path).map(|()| path)
        }),
    };
    match stored {
        Ok(path) => insert(edit, None, &images::markup("Imagem colada", &written(&path, base.as_deref()))),
        Err(e) => {
            message(ui.main, &format!("Não foi possível colar a imagem.\n\n{e}"), MB_ICONWARNING);
        }
    }
    true
}

/// "imagem-2026-12-09-143205.png".
fn pasted_name() -> String {
    let mut now = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut now) };
    format!(
        "imagem-{:04}-{:02}-{:02}-{:02}{:02}{:02}.png",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

unsafe fn global_bytes(handle: HANDLE) -> Vec<u8> {
    if handle.is_null() {
        return Vec::new();
    }
    let pointer = GlobalLock(handle) as *const u8;
    if pointer.is_null() {
        return Vec::new();
    }
    let bytes = std::slice::from_raw_parts(pointer, GlobalSize(handle)).to_vec();
    GlobalUnlock(handle);
    bytes
}

/// Clique num selo: abre a imagem no visualizador.
pub unsafe fn show(ui: Ui, edit: HWND, position: isize) {
    if edit != ui.edit() {
        return;
    }
    if let Some(badge) = editor::badge_at(edit, position) {
        viewer::show(ui, &resolve(&badge.target), &editor::text_in(edit, badge.title));
    }
}

/// Antes de gravar em `path`: copia para a pasta `imagens`, ao lado dele, as imagens que estão na
/// pasta do app (a aba não tinha arquivo) ou que ficariam longe (salvar em outra pasta), e
/// reescreve os caminhos. Entra no desfazer como uma edição.
pub unsafe fn bring_along(ui: Ui, path: &Path) {
    let edit = ui.edit();
    let text = editor::get_text(edit);
    let Some(base) = path.parent().filter(|_| text.contains("![")) else {
        return;
    };
    let old_base = tabs::with(|tab| tab.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from));
    let app_folder = session::data_dir().map(|dir| dir.join(FOLDER));
    if let Some(new) = relocate(&text, old_base.as_deref(), base, app_folder.as_deref()) {
        editor::change_text(edit, &new);
    }
}

/// O texto com as imagens trazidas para `base`, ou `None` se nada mudou. `old_base` é a pasta
/// de antes (nenhuma, se a aba não tinha arquivo); `app_folder`, a pasta de imagens do app.
fn relocate(text: &str, old_base: Option<&Path>, base: &Path, app_folder: Option<&Path>) -> Option<String> {
    let dir = base.join(FOLDER);
    images::rewrite(text, |target| {
        let written_path = PathBuf::from(images::path_of(target));
        let (source, far) = if written_path.is_absolute() {
            let in_app = app_folder.is_some_and(|app| written_path.starts_with(app));
            (written_path.clone(), in_app)
        } else {
            let old = old_base?;
            (old.join(&written_path), !same_path(old, base))
        };
        if !far || !source.is_file() {
            return None;
        }
        match copy_into(&dir, &source) {
            Ok(copy) => Some(images::encode(&written(&copy, Some(base)))),
            // Sem conseguir copiar, ao menos o caminho continua valendo.
            Err(_) if !written_path.is_absolute() => Some(images::encode(&source.to_string_lossy())),
            Err(_) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_image_is_not_copied_twice() {
        let dir = std::env::temp_dir().join(format!("better-notepad-imagens-{}", std::process::id()));
        let first = store(&dir, "foto.png", b"um").unwrap();
        assert_eq!(first.file_name().unwrap(), "foto.png");
        assert_eq!(store(&dir, "foto.png", b"um").unwrap(), first);
        let other = store(&dir, "foto.png", b"dois").unwrap();
        assert_eq!(other.file_name().unwrap(), "foto (2).png");
        assert_eq!(copy_into(&dir, &other).unwrap(), other);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_elsewhere_brings_the_images() {
        let root = std::env::temp_dir().join(format!("better-notepad-salvar-{}", std::process::id()));
        let (notes, other, app) = (root.join("notas"), root.join("outra"), root.join("app").join(FOLDER));
        let pasted = store(&app, "colada.png", b"colada").unwrap();
        store(&notes.join(FOLDER), "foto.png", b"foto").unwrap();
        let app_written = images::encode(&pasted.to_string_lossy());

        // Aba sem arquivo: o que estava na pasta do app vem para junto do arquivo.
        let text = format!("a ![Colada]({app_written}) b ![Sumiu](C:/nao/existe.png)\n");
        let new = relocate(&text, None, &notes, Some(&app)).unwrap();
        assert_eq!(new, "a ![Colada](imagens/colada.png) b ![Sumiu](C:/nao/existe.png)\n");
        assert_eq!(std::fs::read(notes.join(FOLDER).join("colada.png")).unwrap(), b"colada");

        // Na mesma pasta, nada muda; em outra, as relativas são copiadas e o texto fica igual.
        let text = "![Foto](imagens/foto.png) ![Falta](imagens/falta.png)";
        assert_eq!(relocate(text, Some(&notes), &notes, Some(&app)), None);
        assert_eq!(relocate(text, Some(&notes), &other, Some(&app)), None);
        assert_eq!(std::fs::read(other.join(FOLDER).join("foto.png")).unwrap(), b"foto");
        assert!(!other.join(FOLDER).join("falta.png").exists());

        // Relativa com outro nome de pasta: a cópia vai para `imagens`.
        store(&notes.join("fotos"), "praia.png", b"praia").unwrap();
        let new = relocate("![Praia](fotos/praia.png)", Some(&notes), &other, Some(&app)).unwrap();
        assert_eq!(new, "![Praia](imagens/praia.png)");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn written_paths_are_relative_when_possible() {
        let base = Path::new(r"C:\notas");
        assert_eq!(written(Path::new(r"C:\notas\imagens\a.png"), Some(base)), r"imagens\a.png");
        assert_eq!(written(Path::new(r"D:\a.png"), Some(base)), r"D:\a.png");
        assert_eq!(images::encode(&written(Path::new(r"C:\notas\imagens\a b.png"), Some(base))), "imagens/a%20b.png");
    }
}
