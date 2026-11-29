use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    UI::{Input::KeyboardAndMouse::ReleaseCapture, WindowsAndMessaging::*},
};

/// Run on the window's UI thread. The OS owns the move loop and its lifetime.
pub fn start(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info)?;
        if (info.flags & GUI_INMOVESIZE).0 != 0 {
            return Ok(());
        }
        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        // WM_NCLBUTTONDOWN carries signed screen coordinates, not a POINTS pointer.
        let position = u32::from(point.x as u16) | (u32::from(point.y as u16) << 16);
        let _ = ReleaseCapture();
        // Tao 0.37 marks dragging before posting this message and only clears it
        // on WM_EXITSIZEMOVE. A rejected move can leave that flag stuck forever.
        // Queue outside the Tauri callback so the OS move loop cannot hold up
        // application callbacks. No speculative dragging flag survives rejection.
        PostMessageW(
            Some(hwnd),
            WM_NCLBUTTONDOWN,
            WPARAM(HTCAPTION as usize),
            LPARAM(position as isize),
        )
    }
}
