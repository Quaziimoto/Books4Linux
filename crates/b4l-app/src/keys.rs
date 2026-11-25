//! GDK key events -> keymap strings ("j", "G", "C-d", "space", "S-space").

use gtk::gdk;

pub fn key_string(key: gdk::Key, mods: gdk::ModifierType) -> Option<String> {
    let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
    let named = match key {
        gdk::Key::space => Some("space"),
        gdk::Key::Down => Some("down"),
        gdk::Key::Up => Some("up"),
        gdk::Key::Left => Some("left"),
        gdk::Key::Right => Some("right"),
        gdk::Key::Page_Down => Some("page_down"),
        gdk::Key::Page_Up => Some("page_up"),
        gdk::Key::Escape => Some("escape"),
        gdk::Key::Shift_L | gdk::Key::Shift_R | gdk::Key::Control_L | gdk::Key::Control_R => return None,
        _ => None,
    };
    let base = match named {
        // Shift is only meaningful for named keys; for characters it is
        // already folded in ("G" vs "g").
        Some(n) if shift => format!("S-{n}"),
        Some(n) => n.to_string(),
        None => key
            .to_lower()
            .to_unicode()
            .filter(|c| !c.is_control())
            .map(|c| if ctrl { c.to_string() } else { key.to_unicode().unwrap_or(c).to_string() })?,
    };
    Some(if ctrl { format!("C-{base}") } else { base })
}
