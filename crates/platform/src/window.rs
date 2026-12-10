use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::core::BOOL;

/// Draws the title bar of the top-level window `hwnd` dark or light.
///
/// Windows draws it from the system setting; an app with its own light/dark choice must say
/// which one it shows. Fails only if `hwnd` is not a window.
pub fn set_dark_title_bar(hwnd: std::num::NonZeroIsize, dark: bool) -> std::io::Result<()> {
    let value = BOOL::from(dark);
    // SAFETY: DwmSetWindowAttribute reads `size_of::<BOOL>()` bytes from `value`, which lives
    // for the call; an invalid `hwnd` makes it return an error, not misbehave.
    unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd.get() as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_that_is_not_a_window_is_an_error() {
        let bogus = std::num::NonZeroIsize::new(0x7ffe_0001).unwrap();
        assert!(set_dark_title_bar(bogus, true).is_err());
    }
}
