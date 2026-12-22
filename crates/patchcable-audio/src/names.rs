//! Names for apps and Core Audio error codes.

/// An app's name from the path of its executable: the outermost `.app` bundle, or else the file name.
pub fn app_name(path: &str) -> &str {
    let bundle = path.split('/').find_map(|part| part.strip_suffix(".app"));
    match bundle.or_else(|| path.rsplit('/').next()) {
        Some("systemsoundserverd") => "System Sounds",
        Some(name) => name,
        None => path,
    }
}

/// Core Audio status codes are often four letters, such as `!obj`.
pub fn status(code: i32) -> String {
    let bytes = code.to_be_bytes();
    if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        format!("'{}'", bytes.map(char::from).iter().collect::<String>())
    } else {
        code.to_string()
    }
}
