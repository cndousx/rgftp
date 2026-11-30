//! Windows 任务栏集成：传输进度和注意力提示。
//!
//! 状态保存在线程局部变量中，因为 COM 接口和 `HWND` 都绑定在 UI 线程上。
//! 所有调用都是尽力而为：当 COM 或 shell 不可用时，应用仍能在没有叠加图标的情况下正常工作。

#[cfg(not(target_os = "windows"))]
mod platform {
    use gpui_kit::Window;

    pub fn init(_window: &Window) {}

    pub fn set_progress(_transferred: u64, _total: u64) {}

    pub fn clear() {}

    /// 注意力提示（声音 + 任务栏徽章）仅限 Windows。
    pub fn notify() {}

    pub fn clear_notification() {}
}

#[cfg(target_os = "windows")]
mod platform {
    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::{Cell, RefCell};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HICON, IDI_ERROR, KillTimer, LoadIconW, MB_ICONEXCLAMATION, SetTimer,
    };
    use windows::core::{HSTRING, PCWSTR};

    struct TaskbarState {
        list: ITaskbarList3,
    }

    // 该状态仅会在 UI 线程中访问。
    thread_local! {
        static STATE: RefCell<Option<TaskbarState>> = const { RefCell::new(None) };
        static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
        static BLINK_TIMER: Cell<usize> = const { Cell::new(0) };
        static BLINK_VISIBLE: Cell<bool> = const { Cell::new(false) };
    }

    /// 任务栏按钮上闪烁警告徽章的间隔。
    const BLINK_INTERVAL_MS: u32 = 600;

    fn hwnd() -> Option<HWND> {
        WINDOW.with(Cell::get)
    }

    /// 将任务栏列表绑定到应用窗口。
    /// 可安全地重复调用；先前的绑定会被替换。
    pub fn init(window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(win32.hwnd.get() as *mut _);
        WINDOW.with(|cell| cell.set(Some(hwnd)));

        unsafe {
            // 忽略 RPC_E_CHANGED_MODE：如果 COM 已位于其他套间中，shell 对象仍可在进程内创建。
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let Ok(list): windows::core::Result<ITaskbarList3> = CoCreateInstance(
                &TaskbarList,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            ) else {
                return;
            };
            if list.HrInit().is_err() {
                return;
            }
            STATE.with(|state| {
                *state.borrow_mut() = Some(TaskbarState { list });
            });
        }
    }

    /// 当 `total` 已知时显示确定进度条，否则显示跑马灯。
    pub fn set_progress(transferred: u64, total: u64) {
        let Some(hwnd) = hwnd() else {
            return;
        };
        STATE.with(|state| {
            let state = state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            unsafe {
                if total == 0 {
                    let _ = state.list.SetProgressState(hwnd, TBPF_INDETERMINATE);
                } else {
                    let _ = state.list.SetProgressState(hwnd, TBPF_NORMAL);
                    let _ = state
                        .list
                        .SetProgressValue(hwnd, transferred.min(total), total);
                }
            }
        });
    }

    /// 从任务栏按钮上移除叠加图标。
    pub fn clear() {
        let Some(hwnd) = hwnd() else {
            return;
        };
        STATE.with(|state| {
            let state = state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            unsafe {
                let _ = state.list.SetProgressState(hwnd, TBPF_NOPROGRESS);
            }
        });
    }

    /// 在可见和隐藏之间切换红色警告徽章。
    fn set_badge_visible(visible: bool) {
        BLINK_VISIBLE.with(|flag| flag.set(visible));
        let Some(hwnd) = hwnd() else {
            return;
        };
        STATE.with(|state| {
            let state = state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            unsafe {
                if visible {
                    // `IDI_ERROR` 是红色圆形系统图标，即使在任务栏尺寸下也能被识别为警报。
                    if let Ok(icon) = LoadIconW(None, IDI_ERROR) {
                        let description = HSTRING::from("文件已存在，需要确认");
                        let _ = state.list.SetOverlayIcon(hwnd, icon, &description);
                    }
                } else {
                    let _ = state
                        .list
                        .SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null());
                }
            }
        });
    }

    unsafe extern "system" fn blink_timer(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
        let visible = !BLINK_VISIBLE.with(Cell::get);
        set_badge_visible(visible);
    }

    fn stop_blink() {
        let timer = BLINK_TIMER.with(|slot| slot.replace(0));
        if timer != 0 {
            unsafe {
                let _ = KillTimer(None, timer);
            }
        }
    }

    /// 当模态提示需要回答时请求注意：播放系统通知声音，并在任务栏按钮上闪烁红色警告徽章，直到提示被回答。
    pub fn notify() {
        // 声音不依赖任务栏集成，因此即使 COM 或 shell 不可用也要播放。
        unsafe {
            let _ = MessageBeep(MB_ICONEXCLAMATION);
        }

        stop_blink();
        set_badge_visible(true);

        let timer = unsafe { SetTimer(None, 0, BLINK_INTERVAL_MS, Some(blink_timer)) };
        BLINK_TIMER.with(|slot| slot.set(timer));
    }

    /// 停止闪烁，并从任务栏按钮上移除警告徽章。
    pub fn clear_notification() {
        stop_blink();
        set_badge_visible(false);
    }
}

pub use platform::{clear, clear_notification, init, notify, set_progress};
