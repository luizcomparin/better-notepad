//! Aviso de versão nova. Uns segundos depois de abrir, no máximo uma vez por dia, consulta a última
//! versão no GitHub numa thread à parte, pelo WinHTTP do Windows (carregado sob demanda). Havendo
//! uma mais nova, mostra um item no canto direito da barra de menus que leva à página do app.
//! Nada é baixado nem instalado: quem atualiza é a pessoa, pelo instalador.

use super::{message, open_link, session, wide, Ui, UPDATE_NOTICE};
use crate::update::{is_newer, latest_tag, CURRENT};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Página do app, com o instalador da última versão.
pub const PAGE: &str = "https://luizcomparin.github.io/better-notepad/";
pub const UPDATE_TIMER: usize = 6;
/// Enviada pela thread da consulta: o `Box<Checked>` em lparam.
pub const WM_UPDATE_CHECKED: u32 = WM_APP + 4;
const DELAY_MS: u32 = 5_000;
const DAY: u64 = 24 * 60 * 60;

struct Checked {
    /// Pedida em Ajuda > Procurar atualizações: responde mesmo sem novidade ou com erro.
    manual: bool,
    result: Result<String, String>,
}

/// Ao abrir a janela: mostra o aviso de uma consulta anterior e agenda a próxima.
pub unsafe fn start(ui: Ui) {
    if !session::update_check_enabled() {
        return;
    }
    if let Some(latest) = session::latest_version().filter(|v| is_newer(v, CURRENT)) {
        show(ui, &latest);
    }
    SetTimer(ui.main, UPDATE_TIMER, DELAY_MS, None);
}

/// UPDATE_TIMER: consulta, se a última foi há mais de um dia (ou nunca houve).
pub unsafe fn timer(ui: Ui) {
    KillTimer(ui.main, UPDATE_TIMER);
    let due = session::last_update_check().is_none_or(|last| now().saturating_sub(last) >= DAY);
    if session::update_check_enabled() && due {
        check(ui, false);
    }
}

/// Liga ou desliga o aviso. Desligado, some da barra e não há mais consultas.
pub unsafe fn toggle(ui: Ui) {
    let on = !session::update_check_enabled();
    session::set_update_check_enabled(on);
    if on {
        start(ui);
    } else {
        hide(ui);
    }
}

/// Consulta numa thread à parte; a resposta chega em `checked`.
pub unsafe fn check(ui: Ui, manual: bool) {
    // HWND não pode ir para outra thread; o número pode.
    let window = ui.main as usize;
    std::thread::spawn(move || {
        let checked = Box::into_raw(Box::new(Checked { manual, result: fetch() }));
        // Se a janela já fechou, ninguém vai receber: o Box volta para ser liberado.
        if unsafe { PostMessageW(window as HWND, WM_UPDATE_CHECKED, 0, checked as LPARAM) } == 0 {
            drop(unsafe { Box::from_raw(checked) });
        }
    });
}

/// WM_UPDATE_CHECKED.
pub unsafe fn checked(ui: Ui, lparam: LPARAM) {
    let Checked { manual, result } = *Box::from_raw(lparam as *mut Checked);
    match result {
        Ok(latest) => {
            session::save_update_check(now(), &latest);
            if !is_newer(&latest, CURRENT) {
                hide(ui);
                if manual {
                    message(ui.main, &format!("Você já está na versão mais recente ({CURRENT})."), MB_ICONINFORMATION);
                }
                return;
            }
            if session::update_check_enabled() || manual {
                show(ui, &latest);
            }
            if manual {
                let text = format!(
                    "Há uma versão nova: {latest}. Você está na {CURRENT}.\n\n\
                     Abrir a página para baixar o instalador? Ele atualiza o app mesmo aberto, \
                     e as abas e os rascunhos continuam."
                );
                if message(ui.main, &text, MB_ICONINFORMATION | MB_YESNO) == IDYES {
                    open_link(ui, PAGE);
                }
            }
        }
        Err(error) if manual => {
            message(ui.main, &format!("Não foi possível procurar atualizações.\n\n{error}"), MB_ICONWARNING);
        }
        Err(_) => {}
    }
}

/// Item "Nova versão" no canto direito da barra de menus. Um item sem submenu na barra manda
/// WM_COMMAND direto ao ser clicado.
unsafe fn show(ui: Ui, latest: &str) {
    let menu = GetMenu(ui.main);
    let text = wide(&format!("Nova versão: {latest}"));
    if GetMenuState(menu, UPDATE_NOTICE as u32, MF_BYCOMMAND) == u32::MAX {
        AppendMenuW(menu, MF_STRING | MF_RIGHTJUSTIFY, UPDATE_NOTICE as usize, text.as_ptr());
    } else {
        ModifyMenuW(menu, UPDATE_NOTICE as u32, MF_BYCOMMAND | MF_STRING | MF_RIGHTJUSTIFY, UPDATE_NOTICE as usize, text.as_ptr());
    }
    DrawMenuBar(ui.main);
}

unsafe fn hide(ui: Ui) {
    if DeleteMenu(GetMenu(ui.main), UPDATE_NOTICE as u32, MF_BYCOMMAND) != 0 {
        DrawMenuBar(ui.main);
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Handle do WinHTTP, fechado ao sair de escopo.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Handle, String> {
        if handle.is_null() {
            Err(error())
        } else {
            Ok(Handle(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn error() -> String {
    match unsafe { GetLastError() } {
        12002 => "O GitHub demorou demais para responder.".into(),
        12007 | 12029 => "Sem conexão com a internet ou com o GitHub.".into(),
        code => format!("Erro {code} ao falar com o GitHub."),
    }
}

/// Última versão publicada, pela API pública do GitHub (sem token).
fn fetch() -> Result<String, String> {
    unsafe {
        let agent = wide(&format!("BetterNotepad/{CURRENT}"));
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000);
        let connection = Handle::new(WinHttpConnect(session.0, w!("api.github.com"), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let path = w!("/repos/luizcomparin/better-notepad/releases/latest");
        let request =
            Handle::new(WinHttpOpenRequest(connection.0, w!("GET"), path, null(), null(), null(), WINHTTP_FLAG_SECURE))?;
        let headers = w!("Accept: application/vnd.github+json");
        if WinHttpSendRequest(request.0, headers, u32::MAX, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(error());
        }
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let query = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, query, null(), (&raw mut status).cast(), &mut size, null_mut());
        match status {
            200 => {}
            404 => return Err("Ainda não há versões publicadas.".into()),
            _ => return Err(format!("O GitHub respondeu com o código {status}.")),
        }
        let mut body = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let mut read = 0;
            if WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read) == 0 {
                return Err(error());
            }
            if read == 0 || body.len() > 1 << 20 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }
        latest_tag(&String::from_utf8_lossy(&body)).ok_or_else(|| "A resposta do GitHub veio sem a versão.".into())
    }
}
