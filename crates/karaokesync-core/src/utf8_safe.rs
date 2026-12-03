//! Utilidades de manejo de `&str` sin slicing por índice de byte sin validar.
//!
//! En Rust, `s[..N]` sobre una cadena UTF-8 provoca `panic` si un carácter
//! multibyte (`’` U+2019, tildes, CJK, emojis) cruza la frontera del byte `N`.
//! Este módulo opera siempre sobre `s.as_bytes()` o límites `is_char_boundary`.

/// Comprueba prefijos ASCII sin distinción de mayúsculas sobre bytes crudos,
/// inmune a caracteres UTF-8 multibyte en la frontera `prefix.len()`.
pub fn starts_with_ascii_ignore_case(s: &str, prefix: &[u8]) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Retira un prefijo ASCII sin distinción de mayúsculas. Como `prefix` debe ser
/// ASCII válido (`is_ascii()`), su longitud coincide con una frontera UTF-8 válida.
pub fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &[u8]) -> Option<&'a str> {
    if !prefix.is_ascii() {
        return None;
    }
    if starts_with_ascii_ignore_case(s, prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Trunca una cadena UTF-8 sin exceder `max_bytes` y respetando siempre
/// `is_char_boundary`, sin provocar nunca `panic`.
pub fn safe_truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_with_multibyte_on_boundary_never_panics() {
        // '’' (U+2019) ocupa 3 bytes: e2 80 99 -> cruza la frontera 8 en "1234567’a".
        let s_curly = "1234567\u{2019}s Song";
        assert!(!starts_with_ascii_ignore_case(s_curly, b"https://"));
        assert!(strip_ascii_prefix_ignore_case(s_curly, b"https://").is_none());

        // Acento de 2 bytes ('á' = c3 a1) cruzando frontera 8.
        let s_accent = "Canci\u{00f3}n_";
        assert!(!starts_with_ascii_ignore_case(s_accent, b"HTTPS://"));

        // CJK de 3 bytes ('歌') y emoji de 4 bytes ('🎤') cruzando frontera 8.
        let s_cjk = "abcdefg\u{6b4c}xy";
        let s_emoji = "abcdefg\u{1f3a4}z";
        assert!(!starts_with_ascii_ignore_case(s_cjk, b"https://"));
        assert!(!starts_with_ascii_ignore_case(s_emoji, b"https://"));
    }

    #[test]
    fn strip_ascii_prefix_works_with_trailing_multibyte() {
        let url = "HTTPS://github.com/Don\u{2019}tStop/歌🎤";
        let rest = strip_ascii_prefix_ignore_case(url, b"https://");
        assert_eq!(rest, Some("github.com/Don\u{2019}tStop/歌🎤"));
    }

    #[test]
    fn safe_truncate_respects_char_boundaries() {
        let s = "A\u{00e9}\u{2019}\u{1f3a4}"; // bytes: 1 + 2 + 3 + 4 = 10
        assert_eq!(safe_truncate_utf8(s, 0), "");
        assert_eq!(safe_truncate_utf8(s, 1), "A");
        assert_eq!(safe_truncate_utf8(s, 2), "A");
        assert_eq!(safe_truncate_utf8(s, 3), "A\u{00e9}");
        assert_eq!(safe_truncate_utf8(s, 5), "A\u{00e9}");
        assert_eq!(safe_truncate_utf8(s, 6), "A\u{00e9}\u{2019}");
        assert_eq!(safe_truncate_utf8(s, 9), "A\u{00e9}\u{2019}");
        assert_eq!(safe_truncate_utf8(s, 10), s);
    }
}
