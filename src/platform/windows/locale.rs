//! The language Windows shows its own interface in, as a locale name (`de-DE`, `en-US`).
//!
//! Windows sets no `LANG` or `LC_*` variable, so a program that resolves "the desktop's language"
//! from them reads English on every Windows PC. The webview resolves the same choice from the
//! display language, and [`ui_locale`] is that language: `GetUserDefaultUILanguage`, named with
//! `LCIDToLocaleName`. Nothing is written; a language Windows cannot name is `None`.

use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

/// `LOCALE_NAME_MAX_LENGTH`: the longest locale name, with its NUL, in UTF-16 units.
const NAME_UNITS: usize = 85;

/// The locale name of the current user's display language, or `None` when Windows names none.
pub(crate) fn ui_locale() -> Option<String> {
    // SAFETY: the call takes no argument and only reads the user's setting.
    let language = unsafe { GetUserDefaultUILanguage() };
    let mut name = [0u16; NAME_UNITS];
    let capacity = i32::try_from(name.len()).ok()?;
    // SAFETY: `name` is a writable buffer of `capacity` UTF-16 units that outlives the call.
    let written = unsafe { LCIDToLocaleName(u32::from(language), name.as_mut_ptr(), capacity, 0) };
    // The count includes the terminating NUL; zero is a failure.
    let length = usize::try_from(written).ok()?.checked_sub(1)?;
    let text = String::from_utf16(name.get(..length)?).ok()?;
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_language_has_a_locale_name() {
        let name = ui_locale().expect("Windows names its display language");
        assert!(name.len() >= 2 && name.is_ascii(), "{name:?}");
        assert!(!name.contains('\0'));
    }
}
