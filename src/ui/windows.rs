//! Overlay neben dem Infobereich, Tray-Symbol und Einstellungsfenster für Windows 10/11.

use netpulse::app::{App, Setting};
use netpulse::config::{Config, TextColor};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::{io, mem, slice};
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const TIMER_ID: usize = 1;
const MENU_SETTINGS: usize = 1;
const MENU_QUIT: usize = 2;
const CONTROL_FIRST: usize = 100;
const CONTROL_SYMBOLS: usize = 200;
const CONTROL_AUTOSTART: usize = 201;
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const THEME_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

struct State {
    app: RefCell<App>,
    overlay: HWND,
    icon: HICON,
    taskbar_created: u32,
    settings: Cell<HWND>,
    settings_font: Cell<HFONT>,
    adapters: RefCell<Vec<(Option<String>, String)>>,
}

thread_local! {
    // Alle Fenster laufen auf dem Hauptthread. Der Zustand lebt bis Programmende, daher
    // dürfen Fensterprozeduren, die Windows verschachtelt aufruft, ihn gemeinsam nutzen.
    static STATE: Cell<Option<&'static State>> = const { Cell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn copy_wide(target: &mut [u16], text: &str) {
    let max = target.len() - 1;
    let mut length = 0;
    for (slot, unit) in target[..max].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
        length += 1;
    }
    target[length] = 0;
}

/// Schriftfarbe hell? "Wie System" richtet sich nach dem Design der Taskleiste.
fn light_text(color: TextColor) -> bool {
    match color {
        TextColor::Light => true,
        TextColor::Dark => false,
        TextColor::System => {
            let mut value = 0u32;
            let mut size = 4u32;
            // SAFETY: Puffer und Größe passen zu einem DWORD.
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    THEME_KEY,
                    w!("SystemUsesLightTheme"),
                    RRF_RT_REG_DWORD,
                    null_mut(),
                    (&mut value as *mut u32).cast(),
                    &mut size,
                )
            };
            // Ohne Eintrag ist die Taskleiste dunkel.
            status != ERROR_SUCCESS || value == 0
        }
    }
}

/// Bei Vollbildspielen, Videos und Präsentationen soll das Overlay verschwinden.
fn fullscreen_active() -> bool {
    let mut state = 0;
    // SAFETY: state ist ein gültiges Ziel.
    let ok = unsafe { SHQueryUserNotificationState(&mut state) } >= 0;
    ok && matches!(
        state,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
    )
}

/// Zeichnet das Overlay links neben den Infobereich.
fn update_overlay(state: &State) {
    // SAFETY: GDI-Objekte werden geprüft und im selben Block wieder freigegeben; der
    // Pixelpuffer gehört zur Bitmap und wird nur vor DeleteObject gelesen.
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), null());
        let mut bar: RECT = mem::zeroed();
        if taskbar.is_null() || GetWindowRect(taskbar, &mut bar) == 0 || fullscreen_active() {
            ShowWindow(state.overlay, SW_HIDE);
            return;
        }
        let dpi = GetDpiForWindow(taskbar).max(96) as i32;
        let px = |value: i32| value * dpi / 96;
        let (lines, color) = {
            let app = state.app.borrow();
            (app.lines(), app.config.text_color)
        };
        let lines: Vec<Vec<u16>> = lines.iter().map(|l| l.encode_utf16().collect()).collect();

        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let font = CreateFontW(
            -px(if lines.len() > 1 { 12 } else { 14 }),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            // Graustufen statt ClearType: Farbsäume passen nicht zu Transparenz.
            ANTIALIASED_QUALITY as u32,
            (FIXED_PITCH | FF_MODERN) as u32,
            w!("Consolas"),
        );
        let old_font = SelectObject(dc, font);
        let mut text = SIZE { cx: 0, cy: 0 };
        for line in &lines {
            let mut size = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, line.as_ptr(), line.len() as i32, &mut size);
            text.cx = text.cx.max(size.cx);
            text.cy = text.cy.max(size.cy);
        }
        let padding = px(6);
        let (bar_width, bar_height) = (bar.right - bar.left, bar.bottom - bar.top);
        let vertical = bar_height > bar_width;
        let block = text.cy * lines.len() as i32;
        let width = text.cx + 2 * padding;
        let height = if vertical {
            block + 2 * padding
        } else {
            bar_height.max(1)
        };

        let mut info: BITMAPINFO = mem::zeroed();
        info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bitmap.is_null() && !bits.is_null() {
            let old_bitmap = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            for (index, line) in lines.iter().enumerate() {
                let y = (height - block) / 2 + text.cy * index as i32;
                TextOutW(dc, padding, y, line.as_ptr(), line.len() as i32);
            }
            GdiFlush();
            // Weiß auf Schwarz ergibt die Deckkraft. Mindestens 1, sonst gehen Klicks
            // zwischen den Buchstaben durch das Fenster hindurch.
            let light = light_text(color);
            let pixels = slice::from_raw_parts_mut(bits.cast::<u32>(), (width * height) as usize);
            for pixel in pixels {
                let alpha = (*pixel & 0xFF).max(1);
                *pixel = alpha << 24 | if light { alpha * 0x01_01_01 } else { 0 };
            }

            let tray = FindWindowExW(taskbar, null_mut(), w!("TrayNotifyWnd"), null());
            let mut area: RECT = mem::zeroed();
            let found = !tray.is_null()
                && GetWindowRect(tray, &mut area) != 0
                && area.right > area.left
                && area.left > bar.left;
            let position = if vertical {
                let top = if !tray.is_null() && area.top > bar.top {
                    area.top
                } else {
                    bar.bottom
                };
                POINT {
                    x: bar.left,
                    y: top - height,
                }
            } else {
                // Ohne Infobereich bleibt Platz für Uhr und Symbole frei.
                let right = if found {
                    area.left
                } else {
                    bar.right - px(220)
                };
                POINT {
                    x: right - width,
                    y: bar.top,
                }
            };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let origin = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                state.overlay,
                screen,
                &position,
                &size,
                dc,
                &origin,
                0,
                &blend,
                ULW_ALPHA,
            );
            // Die Taskleiste ist selbst "immer im Vordergrund" und schiebt sich sonst davor.
            SetWindowPos(
                state.overlay,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            SelectObject(dc, old_bitmap);
        }
        DeleteObject(bitmap);
        SelectObject(dc, old_font);
        DeleteObject(font);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
    }
}

fn update_tray(state: &State, action: u32) {
    // SAFETY: Alle Felder sind gesetzt oder null, die Größe stimmt.
    unsafe {
        let mut data: NOTIFYICONDATAW = mem::zeroed();
        data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = state.overlay;
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY_MESSAGE;
        data.hIcon = state.icon;
        copy_wide(
            &mut data.szTip,
            &format!("NetPulse: {}", state.app.borrow().summary()),
        );
        Shell_NotifyIconW(action, &data);
    }
}

fn start_timer(state: &State) {
    let interval = state.app.borrow().interval().as_millis() as u32;
    // SAFETY: Gleiche Kennung ersetzt den laufenden Timer.
    unsafe { SetTimer(state.overlay, TIMER_ID, interval, None) };
}

fn show_menu(state: &State) {
    let details = {
        let mut app = state.app.borrow_mut();
        app.refresh_details();
        app.details()
    };
    // SAFETY: Das Menü wird nach der Auswahl zerstört.
    let command = unsafe {
        let menu = CreatePopupMenu();
        for line in details {
            // "&" würde sonst als Tastenkürzel verschluckt.
            AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED,
                0,
                wide(&line.replace('&', "&&")).as_ptr(),
            );
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Einstellungen …"));
        AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("NetPulse beenden"));
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        // Ohne Vordergrundfenster schließt sich das Menü nicht beim Klick daneben.
        SetForegroundWindow(state.overlay);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON;
        let command = TrackPopupMenu(menu, flags, cursor.x, cursor.y, 0, state.overlay, null());
        PostMessageW(state.overlay, WM_NULL, 0, 0);
        DestroyMenu(menu);
        command as usize
    };
    match command {
        MENU_SETTINGS => open_settings(state),
        // SAFETY: Eigenes Fenster.
        MENU_QUIT => unsafe {
            DestroyWindow(state.overlay);
        },
        _ => {}
    }
}

fn report(owner: HWND, result: io::Result<()>) {
    if let Err(error) = result {
        let text = wide(&format!(
            "Die Einstellung ließ sich nicht speichern:\n{error}"
        ));
        // SAFETY: Beide Texte sind nullterminiert.
        unsafe { MessageBoxW(owner, text.as_ptr(), w!("NetPulse"), MB_OK | MB_ICONWARNING) };
    }
}

fn autostart_enabled() -> bool {
    // SAFETY: Fragt nur ab, ob der Wert existiert.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("NetPulse"),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == ERROR_SUCCESS
    }
}

fn set_autostart(enable: bool) -> io::Result<()> {
    let status = if enable {
        let path = std::env::current_exe()?;
        let value = wide(&format!("\"{}\"", path.display()));
        // SAFETY: Länge in Bytes inklusive Nullzeichen.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("NetPulse"),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: Konstante, nullterminierte Namen.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("NetPulse")) }
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if !enable => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn open_settings(state: &State) {
    // SAFETY: Fenster und Steuerelemente gehören diesem Thread; Texte sind nullterminiert.
    unsafe {
        if !state.settings.get().is_null() {
            SetForegroundWindow(state.settings.get());
            return;
        }
        let instance = GetModuleHandleW(null());
        let dpi = GetDpiForSystem().max(96);
        let px = |value: i32| value * dpi as i32 / 96;
        let style = WS_CAPTION | WS_SYSMENU;
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: px(430),
            bottom: px(300),
        };
        AdjustWindowRectExForDpi(&mut frame, style, 0, WS_EX_DLGMODALFRAME, dpi);
        let window = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            w!("NetPulseSettings"),
            w!("NetPulse – Einstellungen"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            frame.right - frame.left,
            frame.bottom - frame.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return;
        }
        state.settings.set(window);
        let font = CreateFontW(
            -px(12),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (VARIABLE_PITCH | FF_SWISS) as u32,
            w!("Segoe UI"),
        );
        state.settings_font.set(font);
        let control = |class: PCWSTR, text: &str, style: u32, rect: [i32; 4], id: usize| {
            let [x, y, width, height] = rect.map(px);
            let handle = CreateWindowExW(
                0,
                class,
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                window,
                id as HMENU,
                instance,
                null(),
            );
            SendMessageW(handle, WM_SETFONT, font as usize, 1);
            handle
        };

        state.app.borrow_mut().refresh_details();
        let app = state.app.borrow();
        let adapters = app.adapters();
        for (row, setting) in Setting::ALL.into_iter().enumerate() {
            let y = 16 + row as i32 * 34;
            control(w!("STATIC"), setting.label(), 0, [16, y + 4, 120, 20], 0);
            let combo = control(
                w!("COMBOBOX"),
                "",
                CBS_DROPDOWNLIST as u32 | WS_TABSTOP | WS_VSCROLL,
                [140, y, 274, 300],
                CONTROL_FIRST + row,
            );
            let (labels, index) = app.options(setting, &adapters);
            for label in labels {
                SendMessageW(combo, CB_ADDSTRING, 0, wide(&label).as_ptr() as LPARAM);
            }
            SendMessageW(combo, CB_SETCURSEL, index, 0);
        }
        for (text, y, id, on) in [
            (
                "Symbole ↓ und ↑ anzeigen",
                224,
                CONTROL_SYMBOLS,
                app.config.show_symbols,
            ),
            (
                "Bei Systemstart automatisch ausführen",
                254,
                CONTROL_AUTOSTART,
                autostart_enabled(),
            ),
        ] {
            let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
            let button = control(w!("BUTTON"), text, style, [140, y, 274, 24], id);
            set_checked(button, on);
        }
        drop(app);
        *state.adapters.borrow_mut() = adapters;
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
    }
}

fn set_checked(button: HWND, on: bool) {
    let value = if on { BST_CHECKED } else { BST_UNCHECKED };
    // SAFETY: Nachricht an ein eigenes Steuerelement.
    unsafe { SendMessageW(button, BM_SETCHECK, value as usize, 0) };
}

fn settings_command(state: &State, window: HWND, wparam: WPARAM, control: HWND) {
    let (id, code) = (wparam & 0xFFFF, (wparam >> 16) as u32);
    // SAFETY: Nachrichten an eigene Steuerelemente.
    let checked = || unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) == BST_CHECKED as LRESULT };
    match id {
        CONTROL_SYMBOLS if code == BN_CLICKED => {
            let result = state.app.borrow_mut().set_show_symbols(checked());
            update_overlay(state);
            report(window, result);
        }
        CONTROL_AUTOSTART if code == BN_CLICKED => {
            report(window, set_autostart(checked()));
            set_checked(control, autostart_enabled());
        }
        _ if code == CBN_SELCHANGE && id >= CONTROL_FIRST => {
            let Some(&setting) = Setting::ALL.get(id - CONTROL_FIRST) else {
                return;
            };
            // SAFETY: siehe oben.
            let index = unsafe { SendMessageW(control, CB_GETCURSEL, 0, 0) }.max(0) as usize;
            let result = state
                .app
                .borrow_mut()
                .choose(setting, index, &state.adapters.borrow());
            if setting == Setting::Interval {
                start_timer(state);
            }
            update_overlay(state);
            report(window, result);
        }
        _ => {}
    }
}

unsafe extern "system" fn overlay_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(state) = STATE.get() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_TIMER => {
            state.app.borrow_mut().tick();
            update_overlay(state);
            update_tray(state, NIM_MODIFY);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => show_menu(state),
        TRAY_MESSAGE if matches!(lparam as u32, WM_LBUTTONUP | WM_RBUTTONUP) => show_menu(state),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => update_overlay(state),
        WM_DESTROY => {
            update_tray(state, NIM_DELETE);
            PostQuitMessage(0);
        }
        // Der Explorer wurde neu gestartet und hat das Symbol vergessen.
        _ if message == state.taskbar_created => {
            update_tray(state, NIM_ADD);
            update_overlay(state);
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

unsafe extern "system" fn settings_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(state) = STATE.get() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        // Esc kommt über IsDialogMessageW als IDCANCEL an.
        WM_COMMAND if wparam & 0xFFFF == IDCANCEL as usize => {
            DestroyWindow(window);
        }
        WM_COMMAND => settings_command(state, window, wparam, lparam as HWND),
        WM_NCDESTROY => {
            state.settings.set(null_mut());
            DeleteObject(state.settings_font.replace(null_mut()));
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

pub fn run() {
    // SAFETY: Übliche Win32-Initialisierung auf dem Hauptthread, Rückgaben werden geprüft.
    unsafe {
        CreateMutexW(null(), 0, w!("Local\\NetPulseSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        // 1 ist die Kennung, unter der winresource das Symbol ablegt.
        let mut icon = LoadIconW(instance, 1 as PCWSTR);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        let register = |name: PCWSTR, procedure: WNDPROC, background: HBRUSH| {
            let mut class: WNDCLASSW = mem::zeroed();
            class.lpfnWndProc = procedure;
            class.hInstance = instance;
            class.hIcon = icon;
            class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            class.hbrBackground = background;
            class.lpszClassName = name;
            RegisterClassW(&class);
        };
        register(w!("NetPulseOverlay"), Some(overlay_proc), null_mut());
        // Systemfarbe + 1 ist die Win32-Schreibweise für einen Systempinsel.
        register(
            w!("NetPulseSettings"),
            Some(settings_proc),
            (COLOR_BTNFACE + 1) as usize as HBRUSH,
        );

        let overlay = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("NetPulseOverlay"),
            w!("NetPulse"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if overlay.is_null() {
            return;
        }
        let state: &'static State = Box::leak(Box::new(State {
            app: RefCell::new(App::new(Config::load())),
            overlay,
            icon,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            settings: Cell::new(null_mut()),
            settings_font: Cell::new(null_mut()),
            adapters: RefCell::new(Vec::new()),
        }));
        STATE.set(Some(state));
        update_tray(state, NIM_ADD);
        update_overlay(state);
        start_timer(state);

        let mut message: MSG = mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            let settings = state.settings.get();
            if settings.is_null() || IsDialogMessageW(settings, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
