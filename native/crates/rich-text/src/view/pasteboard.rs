//! The HTML flavour of the OS pasteboard. GPUI's clipboard only carries plain text (with
//! private metadata) and images, but rich paste needs the platform HTML flavour, and copied
//! text should paste with its formatting into other apps.
//!
//! macOS uses `public.html`; Windows reads the raw `HTML Format` (CF_HTML) bytes through the
//! shared [`crate::cf_html`] parser. Other platforms report no HTML support.

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSData, NSString};

    const HTML_TYPE: &str = "public.html";

    fn general() -> Option<Retained<AnyObject>> {
        unsafe { msg_send![class!(NSPasteboard), generalPasteboard] }
    }

    /// The pasteboard's HTML, if it has any.
    pub fn read_html() -> Option<String> {
        let pasteboard = general()?;
        let kind = NSString::from_str(HTML_TYPE);
        let data: Option<Retained<NSData>> = unsafe { msg_send![&*pasteboard, dataForType: &*kind] };
        let bytes = data?.to_vec();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Adds an HTML flavour to what is on the pasteboard (call right after writing the text).
    pub fn add_html(html: &str) {
        let Some(pasteboard) = general() else { return };
        let kind = NSString::from_str(HTML_TYPE);
        let data = NSData::with_bytes(html.as_bytes());
        let _: bool = unsafe { msg_send![&*pasteboard, setData: &*data, forType: &*kind] };
    }

    /// The macOS pasteboard change counter is not used by the editor; callers read the HTML.
    pub fn sequence() -> Option<u32> {
        None
    }

    /// Whether the pasteboard currently offers HTML.
    pub fn has_html() -> bool {
        read_html().is_some()
    }
}

#[cfg(target_os = "windows")]
mod imp {
    /// Reads the CF_HTML payload from the Windows clipboard and returns its fragment.
    pub fn read_html() -> Option<String> {
        let raw = crate::cf_html::read_cf_html()?;
        crate::cf_html::parse_cf_html(&raw).ok().filter(|html| !html.trim().is_empty())
    }

    /// Windows HTML is read from `HTML Format`; writing it is not required by the editor.
    pub fn add_html(_html: &str) {}

    /// The Windows clipboard sequence number, when it can be read.
    pub fn sequence() -> Option<u32> {
        crate::cf_html::clipboard_sequence()
    }

    /// Whether the clipboard currently offers an `HTML Format` payload.
    pub fn has_html() -> bool {
        crate::cf_html::clipboard_has_html()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    pub fn read_html() -> Option<String> {
        None
    }

    pub fn add_html(_html: &str) {}

    pub fn sequence() -> Option<u32> {
        None
    }

    pub fn has_html() -> bool {
        false
    }
}

pub use imp::{add_html, has_html, read_html, sequence};
