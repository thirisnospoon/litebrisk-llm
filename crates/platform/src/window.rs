use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCaretBlinkTime, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::BOOL;

/// Whether "Animation effects" are on in Windows; on when it does not say.
pub fn animations_on() -> bool {
    let mut on = BOOL::from(true);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to `on`, which lives for the call.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_err() || on.as_bool()
}

/// Whether the text cursor blinks: some people turn that off in Windows.
pub fn cursor_blinks() -> bool {
    // SAFETY: takes nothing and returns a number.
    unsafe { GetCaretBlinkTime() != u32::MAX }
}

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
