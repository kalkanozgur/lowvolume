//! Win32 tarafı (spec §3–4): WH_MOUSE_LL hook thread'i, taskbar tespiti, SendInput, named mutex.

use crate::Shared;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Sender, SyncSender};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, POINT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_VOLUME_DOWN,
    VK_VOLUME_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetMessageW, HC_ACTION,
    HHOOK, KillTimer, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_APP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_TIMER, WindowFromPoint,
};

/// Hook thread'ine: config değişti, rehook zamanlayıcısını yeniden kur.
pub(crate) const WM_APP_RELOAD: u32 = WM_APP + 1;
/// Callback → hook thread'i: imleç taskbar dışında, hook'u kaldırıp yoklamaya geç.
const WM_APP_LEFT: u32 = WM_APP + 2;
/// Yoklama aralığı = taskbar'a girince tekerleğin görülmeyebileceği en uzun süre.
const POLL_MS: u32 = 50;
/// İmleç bu kadar yoklama boyunca durursa hook geri kurulur, zamanlayıcı durur (boşta 0 uyanma).
const STILL_POLLS: u32 = 20;
const MUTEX_NAME: &str = "Local\\LowMonitor.Volume\0";
/// Tek olayda gönderilecek en fazla çentik (aşırı hızlı tekerlekte SendInput dizisini sınırlar).
const MAX_TICKS: usize = 50;

struct Ctx {
    tx: Sender<i16>,
    shared: Arc<Shared>,
    /// Son hareket sorgusunun zamanı (`MSLLHOOKSTRUCT::time`, ms).
    checked: Cell<u32>,
}

thread_local! {
    // Hook callback'i yalnız hook'u kuran thread'de çalışır → kilitsiz erişim.
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

pub(crate) fn is_taskbar(class: &[u16], primary: bool, secondary: bool) -> bool {
    let eq = |s: &str| s.encode_utf16().eq(class.iter().copied());
    (primary && eq("Shell_TrayWnd")) || (secondary && eq("Shell_SecondaryTrayWnd"))
}

/// `pt` (fiziksel) etkin bir taskbar'ın üstünde mi? Yalnız WindowFromPoint + sınıf adı.
fn over_taskbar(pt: POINT, s: &Shared) -> bool {
    // Windows LL hook callback'ini thread'in DPI bağlamıyla değil DPI-unaware çağırır: %100 dışı ölçekli
    // monitörde (ör. %125 ikincil) fiziksel `pt` için WindowFromPoint NULL döner. Bağlam burada kurulur, geri alınır.
    // SAFETY: saf Win32 sorguları; geçersiz/NULL HWND'de 0 döner. Eski bağlam NULL ise geri alma zararsız başarısız olur.
    let (root, mut buf) = unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let root = GetAncestor(WindowFromPoint(pt), GA_ROOT);
        SetThreadDpiAwarenessContext(old);
        (root, [0u16; 32])
    };
    if root.is_null() {
        return false;
    }
    // SAFETY: buf 32 eleman, uzunluk doğru verildi.
    let n = unsafe { GetClassNameW(root, buf.as_mut_ptr(), buf.len() as i32) };
    let class = &buf[..n.max(0) as usize];
    is_taskbar(class, s.primary.load(Relaxed), s.secondary.load(Relaxed))
}

impl Ctx {
    /// true → olay yutulur. Taskbar sorgusu + kanal / kendi thread'ine mesaj; blok iş yok.
    fn handle(&self, msg: u32, ms: &MSLLHOOKSTRUCT) -> bool {
        let s = &self.shared;
        // Taskbar sorgusu olayın kendisinden pahalı → harekette en çok POLL_MS'de bir.
        if msg == WM_MOUSEMOVE {
            if ms.time.wrapping_sub(self.checked.get()) < POLL_MS {
                return false;
            }
            self.checked.set(ms.time);
        }
        if !over_taskbar(ms.pt, s) {
            // SAFETY: argümansız; callback hook thread'inde çalışır.
            post(unsafe { GetCurrentThreadId() }, WM_APP_LEFT);
            return false;
        }
        if msg != WM_MOUSEWHEEL
            || !s.enabled.load(Relaxed)
            || (s.ignore_injected.load(Relaxed) && ms.flags & LLMHF_INJECTED != 0)
        {
            return false;
        }
        // Yüksek WORD = işaretli delta. Worker ölmüşse olayı geçir.
        self.tx.send((ms.mouseData >> 16) as u16 as i16).is_ok()
    }
}

unsafe extern "system" fn proc(code: i32, wp: usize, lp: isize) -> isize {
    if code == HC_ACTION as i32 {
        // SAFETY: WH_MOUSE_LL + HC_ACTION → lp geçerli bir MSLLHOOKSTRUCT'a işaret eder.
        let ms = unsafe { &*(lp as *const MSLLHOOKSTRUCT) };
        let eaten = CTX.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|ctx| ctx.handle(wp as u32, ms))
        });
        if eaten {
            return 1;
        }
    }
    // SAFETY: zincirdeki sonraki hook'a aynı argümanlar.
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

/// Yoklama tiki: hook geri kurulsun mu? Taskbar üstünde hemen, imleç durduysa `STILL_POLLS` tik sonra.
fn should_hook(over: bool, moved: bool, still: &mut u32) -> bool {
    *still = if moved { 0 } else { *still + 1 };
    over || *still >= STILL_POLLS
}

fn install() -> HHOOK {
    // SAFETY: proc 'static; LL hook'ta hmod olarak kendi modülümüz yeterli.
    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(proc), GetModuleHandleW(null()), 0) }
}

/// Eski zamanlayıcıyı durdurur, config'teki aralıkla yenisini kurar (0 = yok).
fn arm_timer(old: usize, shared: &Shared) -> usize {
    // SAFETY: thread zamanlayıcısı (HWND NULL); old=0 ise KillTimer zararsız başarısız olur.
    unsafe {
        if old != 0 {
            KillTimer(null_mut(), old);
        }
        match shared.rehook_ms.load(Relaxed) {
            0 => 0,
            ms => SetTimer(null_mut(), 0, ms, None),
        }
    }
}

/// Hook thread gövdesi. Hazır olunca `ready`'ye thread id (veya kurulum hatası) yazar.
pub(crate) fn run(tx: Sender<i16>, shared: Arc<Shared>, ready: SyncSender<Result<u32, u32>>) {
    // SAFETY: PeekMessage thread mesaj kuyruğunu oluşturur (PostThreadMessage için).
    // DPI: yoklamadaki GetCursorPos fiziksel koordinat versin; callback bağlamı ayrıca `over_taskbar`'da.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
    }
    CTX.with(|c| {
        *c.borrow_mut() = Some(Ctx {
            tx,
            shared: shared.clone(),
            checked: Cell::new(0),
        })
    });

    let mut hook = install();
    if hook.is_null() {
        // SAFETY: hemen ardından son hata kodu.
        let _ = ready.send(Err(unsafe { GetLastError() }));
        CTX.with(|c| c.borrow_mut().take());
        return;
    }
    // SAFETY: argümansız.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    let mut timer = arm_timer(0, &shared);
    // Her fare olayı LL hook thread'ini uyandırır (~40 µs) → taskbar dışında hareket varken hook yok, `poll` var.
    let mut poll = 0usize; // 0 = hook kurulu
    let mut last = POINT { x: 0, y: 0 };
    let mut still = 0;

    // SAFETY: msg bu thread'in yığınında; GetMessage 0 (WM_QUIT) veya -1 (hata) → çık.
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        match msg.message {
            WM_APP_LEFT if poll == 0 => {
                // SAFETY: thread zamanlayıcısı; hook bu thread'de kuruldu. Zamanlayıcı kurulamazsa hook kalır.
                unsafe {
                    poll = SetTimer(null_mut(), 0, POLL_MS, None);
                    if poll != 0 {
                        UnhookWindowsHookEx(hook);
                        hook = null_mut();
                    }
                }
                still = 0;
            }
            WM_TIMER if poll != 0 && msg.wParam == poll => {
                let mut pt = last;
                // SAFETY: pt yerel. Başarısızsa (kilit ekranı / UAC) pt değişmez → imleç duruyor sayılır.
                unsafe { GetCursorPos(&mut pt) };
                let moved = (pt.x, pt.y) != (last.x, last.y);
                last = pt;
                if should_hook(over_taskbar(pt, &shared), moved, &mut still) {
                    hook = install();
                    if !hook.is_null() {
                        // SAFETY: bu thread'in zamanlayıcısı.
                        unsafe { KillTimer(null_mut(), poll) };
                        poll = 0;
                    } // başarısızsa bir sonraki yoklamada tekrar denenir
                }
            }
            WM_TIMER if poll == 0 && msg.wParam == timer => {
                // Windows zaman aşımında hook'u sessizce düşürebilir, tespit API'si yok → periyodik yeniden kur.
                // SAFETY: hook bu thread'de kuruldu; NULL ise Unhook zararsız başarısız olur.
                unsafe { UnhookWindowsHookEx(hook) };
                hook = install(); // başarısızsa bir sonraki tikte tekrar denenir
            }
            WM_APP_RELOAD => timer = arm_timer(timer, &shared),
            _ => {}
        }
    }
    for t in [timer, poll] {
        if t != 0 {
            // SAFETY: bu thread'in zamanlayıcısı.
            unsafe { KillTimer(null_mut(), t) };
        }
    }
    if !hook.is_null() {
        // SAFETY: bu thread'de kurulan hook.
        unsafe { UnhookWindowsHookEx(hook) };
    }
    CTX.with(|c| c.borrow_mut().take()); // tx düşer → worker çıkar
}

/// Hook thread'ine mesaj (WM_QUIT / WM_APP_RELOAD).
pub(crate) fn post(tid: u32, msg: u32) {
    // SAFETY: tid bu kütüphanenin hook thread'i; thread bittiyse çağrı başarısız olur, zararsız.
    unsafe { PostThreadMessageW(tid, msg, 0, 0) };
}

pub(crate) const QUIT: u32 = WM_QUIT;

/// `ticks` > 0 ses aç, < 0 kıs. Windows yerel flyout'u gösterir; adım %2 (Windows).
pub(crate) fn send_volume(ticks: i32) {
    let n = (ticks.unsigned_abs() as usize).min(MAX_TICKS);
    if n == 0 {
        return;
    }
    let vk = if ticks > 0 {
        VK_VOLUME_UP
    } else {
        VK_VOLUME_DOWN
    };
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs: Vec<INPUT> = (0..n)
        .flat_map(|_| [key(0), key(KEYEVENTF_KEYUP)])
        .collect();
    // SAFETY: inputs geçerli dilim, eleman boyutu doğru.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

/// Süreçler arası tek hook: `Local\LowMonitor.Volume`. Drop → handle kapanır.
pub(crate) struct NamedMutex(HANDLE);
// SAFETY: çekirdek nesne handle'ı thread'e bağlı değil; yalnız Drop'ta kapatılır.
unsafe impl Send for NamedMutex {}
unsafe impl Sync for NamedMutex {}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        // SAFETY: CreateMutexW'den gelen geçerli handle, bir kez kapatılır.
        unsafe { CloseHandle(self.0) };
    }
}

pub(crate) enum MutexError {
    AlreadyRunning,
    Os(u32),
}

pub(crate) fn acquire_mutex() -> Result<NamedMutex, MutexError> {
    let name: Vec<u16> = MUTEX_NAME.encode_utf16().collect();
    // SAFETY: name NUL sonlu; GetLastError hemen ardından okunur.
    unsafe {
        let h = CreateMutexW(null(), 0, name.as_ptr());
        let err = GetLastError();
        if h.is_null() {
            return Err(MutexError::Os(err));
        }
        if err == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return Err(MutexError::AlreadyRunning);
        }
        Ok(NamedMutex(h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn taskbar_classes() {
        assert!(is_taskbar(&w("Shell_TrayWnd"), true, false));
        assert!(!is_taskbar(&w("Shell_TrayWnd"), false, true));
        assert!(is_taskbar(&w("Shell_SecondaryTrayWnd"), false, true));
        assert!(!is_taskbar(&w("Shell_SecondaryTrayWnd"), true, false));
        assert!(!is_taskbar(&w("Shell_TrayWndX"), true, true));
        assert!(!is_taskbar(&w("Chrome_WidgetWin_1"), true, true));
        assert!(!is_taskbar(&[], true, true));
    }

    #[test]
    fn hook_returns_over_taskbar_or_when_still() {
        let mut still = 0;
        assert!(should_hook(true, true, &mut still));
        for _ in 1..STILL_POLLS {
            assert!(!should_hook(false, false, &mut still));
        }
        assert!(!should_hook(false, true, &mut still)); // hareket sayacı sıfırlar
        for _ in 1..STILL_POLLS {
            assert!(!should_hook(false, false, &mut still));
        }
        assert!(should_hook(false, false, &mut still));
    }

    #[test]
    fn mutex_is_exclusive() {
        let a = acquire_mutex().ok().expect("ilk alım");
        assert!(matches!(acquire_mutex(), Err(MutexError::AlreadyRunning)));
        drop(a);
        assert!(acquire_mutex().is_ok());
    }
}
