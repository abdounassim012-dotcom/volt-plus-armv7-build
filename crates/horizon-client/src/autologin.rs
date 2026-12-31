//! #146 Auto Login: one saved password per server address.
//!
//! The password lives in `horizon-extras.txt` with the rest of the mods'
//! settings, in this app's private storage, and is only ever sent to the
//! server it was saved for, as `/login` or `/register`. Nothing here reads
//! another player's messages or touches anything but this client's own login.

/// The key an address is stored under: lowercased, and with the characters the
/// settings file uses as separators replaced, so `host:25565` keeps its port.
pub fn key(address: &str) -> String {
    address
        .trim()
        .to_ascii_lowercase()
        .replace([':', '/', ' '], "_")
}

/// The password saved for this address, if one is.
pub fn password_for<'a>(entries: &'a [(String, String)], address: &str) -> Option<&'a str> {
    let key = key(address);
    entries
        .iter()
        .find(|(server, _)| *server == key)
        .map(|(_, password)| password.as_str())
}

/// What a chat line asks for: `Some(true)` a register, `Some(false)` a login.
pub fn prompt_kind(line: &str) -> Option<bool> {
    let lower = line.to_ascii_lowercase();
    // Only command forms count: a password is never sent because a line merely
    // mentions logging in. A false negative costs a manual login; a false
    // positive would type the password at a server that never asked.
    if lower.contains("/register") || lower.contains("please register") || lower.contains("/reg ") {
        return Some(true);
    }
    if lower.contains("/login")
        || lower.contains("/l ")
        || lower.contains("please login")
        || lower.contains("please log in")
        || lower.contains("login with")
        || lower.contains("log in with")
    {
        return Some(false);
    }
    None
}
